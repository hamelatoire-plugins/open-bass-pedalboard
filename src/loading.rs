//! Loads the NAM pedal's model and the Cab pedal's impulse response, builds their engines and
//! posts them to the audio thread (ADR 0021). Adapted from Open NAM Player's `loader.rs` (its
//! ADR 0006): it runs on nice-plug's background thread, or on the host's thread in `activate()`,
//! and hands each engine over lock-free through a `Mailbox`.

use crate::engine::{block_for, CabEngine, Mailbox, ModelEngine};
use crate::ir::{self, Ir};
use crate::nam::{Metadata, NamFile};
use nice_plug::prelude::AtomicF32;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// The longest cabinet IR convolved. Cabinets ring for well under this.
pub const MAX_IR_MS: f32 = 500.0;
/// Points in the cabinet's frequency response display.
pub const RESPONSE_POINTS: usize = 160;
/// The largest .nam file read. Big captures are a few megabytes.
const MAX_MODEL_BYTES: u64 = 64 << 20;
/// Models with more weights than this are heavy (ADR 0047): a 16-channel, 10-layer WaveNet has
/// about 18,700, and the 8-channel, 10-layer one about 4,900, which still runs at over 20x realtime.
pub const HEAVY_WEIGHTS: usize = 10_000;

/// The mailboxes the loader posts engines into and the board takes them from. Shared by both.
#[derive(Default)]
pub struct Engines {
    pub models: Mailbox<ModelEngine>,
    pub cabs: Mailbox<CabEngine>,
}

impl Engines {
    /// Frees engines the audio thread is done with. Not for the audio thread.
    pub fn collect(&self) {
        self.models.collect();
        self.cabs.collect();
    }
}

/// What the editor shows about the loaded model. Only the loader and the editor lock it.
#[derive(Clone, Debug, Default)]
pub struct ModelStatus {
    /// The file's name, or empty when none is loaded.
    pub name: String,
    pub error: Option<String>,
    pub architecture: String,
    pub sample_rate: Option<f32>,
    pub metadata: Metadata,
    /// The delay resampling adds, in samples at the session's rate.
    pub latency: usize,
    /// A warning when the model is heavy for a bass rig's CPU (ADR 0047), or none.
    pub warning: Option<String>,
}

/// What the editor shows about the loaded cabinet IR.
#[derive(Clone, Debug, Default)]
pub struct CabStatus {
    pub name: String,
    pub error: Option<String>,
    pub seconds: f32,
    pub truncated: bool,
    /// The response's magnitude in dB at [`ir::response_frequency`]'s points.
    pub response: Vec<f32>,
}

/// Coalesces requests to rebuild one engine, so clicking quickly doesn't pile up tasks.
#[derive(Default)]
struct Requests {
    requested: AtomicU32,
    busy: AtomicBool,
}

impl Requests {
    fn request(&self, schedule: impl FnOnce()) {
        self.requested.fetch_add(1, Ordering::AcqRel);
        if !self.busy.swap(true, Ordering::AcqRel) {
            schedule();
        }
    }

    fn run(&self, build: impl Fn()) {
        loop {
            let seen = self.requested.load(Ordering::Acquire);
            build();
            if self.requested.load(Ordering::Acquire) == seen {
                self.busy.store(false, Ordering::Release);
                if self.requested.load(Ordering::Acquire) == seen || self.busy.swap(true, Ordering::AcqRel) {
                    return;
                }
            }
        }
    }
}

struct CachedCab {
    path: PathBuf,
    sample_rate: f32,
    ir: Ir,
    truncated: bool,
}

pub struct Loader {
    pub engines: Arc<Engines>,
    /// The chosen files, saved with the session (`nam-path` and `ir-path`). Only the loader and
    /// the editor lock them.
    model_path: Arc<Mutex<String>>,
    ir_path: Arc<Mutex<String>>,
    pub model_status: Mutex<ModelStatus>,
    pub cab_status: Mutex<CabStatus>,
    pub sample_rate: AtomicF32,
    pub bus_channels: AtomicUsize,
    model_cache: Mutex<Option<(PathBuf, NamFile, usize)>>,
    cab_cache: Mutex<Option<CachedCab>>,
    model_requests: Requests,
    cab_requests: Requests,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn file_name(path: &str) -> String {
    let p = Path::new(path);
    p.file_name().map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

impl Loader {
    pub fn new(engines: Arc<Engines>, model_path: Arc<Mutex<String>>, ir_path: Arc<Mutex<String>>) -> Self {
        Self {
            engines,
            model_path,
            ir_path,
            model_status: Mutex::new(ModelStatus::default()),
            cab_status: Mutex::new(CabStatus::default()),
            sample_rate: AtomicF32::new(48_000.0),
            bus_channels: AtomicUsize::new(2),
            model_cache: Mutex::new(None),
            cab_cache: Mutex::new(None),
            model_requests: Requests::default(),
            cab_requests: Requests::default(),
        }
    }

    /// Asks for the model to be rebuilt. `schedule` queues [`run_model`](Self::run_model) on the
    /// background thread, and is only called when no build is queued or running.
    pub fn request_model(&self, schedule: impl FnOnce()) {
        self.model_requests.request(schedule);
    }

    pub fn request_cab(&self, schedule: impl FnOnce()) {
        self.cab_requests.request(schedule);
    }

    pub fn run_model(&self) {
        self.model_requests.run(|| self.build_model());
    }

    pub fn run_cab(&self) {
        self.cab_requests.run(|| self.build_cab());
    }

    pub fn model_path(&self) -> String {
        lock(&self.model_path).clone()
    }

    pub fn ir_path(&self) -> String {
        lock(&self.ir_path).clone()
    }

    pub fn set_model_path(&self, path: String) {
        *lock(&self.model_path) = path;
    }

    pub fn set_ir_path(&self, path: String) {
        *lock(&self.ir_path) = path;
    }

    /// Reads the model file if it changed, prewarms a copy at the current rate and posts it.
    pub fn build_model(&self) {
        self.engines.models.collect();
        let path = self.model_path();
        let host_rate = self.sample_rate.load(Ordering::Relaxed);
        let mut cache = lock(&self.model_cache);
        if path.is_empty() {
            *cache = None;
            *lock(&self.model_status) = ModelStatus::default();
            self.engines.models.post(Box::new(ModelEngine::empty()));
            return;
        }
        let file_path = PathBuf::from(&path);
        if cache.as_ref().is_none_or(|(p, _, _)| *p != file_path) {
            match read_model(&file_path) {
                Ok((file, weights)) => *cache = Some((file_path.clone(), file, weights)),
                Err(error) => {
                    // Keep playing what's loaded, and say why the new file isn't.
                    let mut status = lock(&self.model_status);
                    status.name = file_name(&path);
                    status.error = Some(error);
                    return;
                }
            }
        }
        let Some((_, file, weights)) = cache.as_ref() else { return };
        let engine = ModelEngine::new(file.model.clone(), file.sample_rate, host_rate, file.metadata.loudness);
        let status = ModelStatus {
            name: file_name(&path),
            error: None,
            architecture: file.architecture.clone(),
            sample_rate: file.sample_rate,
            metadata: file.metadata.clone(),
            latency: engine.latency(),
            warning: heavy_warning(*weights),
        };
        self.engines.models.post(Box::new(engine));
        *lock(&self.model_status) = status;
    }

    /// Reads the IR file if it or the rate changed, normalizes it and posts its engine.
    pub fn build_cab(&self) {
        self.engines.cabs.collect();
        let path = self.ir_path();
        let sample_rate = self.sample_rate.load(Ordering::Relaxed);
        let bus_channels = self.bus_channels.load(Ordering::Relaxed);
        let mut cache = lock(&self.cab_cache);
        if path.is_empty() {
            *cache = None;
            *lock(&self.cab_status) = CabStatus::default();
            self.engines.cabs.post(Box::new(CabEngine::empty()));
            return;
        }
        let file_path = PathBuf::from(&path);
        if cache.as_ref().is_none_or(|c| c.path != file_path || c.sample_rate != sample_rate) {
            match read_cab(&file_path, sample_rate) {
                Ok(c) => *cache = Some(c),
                Err(error) => {
                    let mut status = lock(&self.cab_status);
                    status.name = file_name(&path);
                    status.error = Some(error);
                    return;
                }
            }
        }
        let Some(c) = cache.as_ref() else { return };
        let shaped = ir::shape(&c.ir, 0.0, MAX_IR_MS, true);
        let status = CabStatus {
            name: file_name(&path),
            error: None,
            seconds: shaped.first().map_or(0, Vec::len) as f32 / sample_rate,
            truncated: c.truncated,
            response: ir::response(&shaped, sample_rate, RESPONSE_POINTS),
        };
        self.engines.cabs.post(Box::new(CabEngine::new(&shaped, bus_channels, block_for(sample_rate))));
        *lock(&self.cab_status) = status;
    }
}

/// The file and the weights of the model that plays (for a slimmable container, its largest size).
fn read_model(path: &Path) -> Result<(NamFile, usize), String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_MODEL_BYTES {
        return Err("the file is too big to be a model".to_owned());
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let json: Value = serde_json::from_str(&text).map_err(|e| format!("not a .nam file ({e})"))?;
    let file = NamFile::from_json(&json)?;
    Ok((file, weight_count(&json)))
}

fn weight_count(json: &Value) -> usize {
    if json.get("architecture").and_then(Value::as_str) == Some("SlimmableContainer") {
        let largest = json.get("config").and_then(|c| c.get("submodels")).and_then(Value::as_array).and_then(|s| s.last()).and_then(|s| s.get("model"));
        if let Some(largest) = largest {
            return weight_count(largest);
        }
    }
    json.get("weights").and_then(Value::as_array).map_or(0, Vec::len)
}

/// The warning for a heavy model, shown when it loads (ADR 0047).
pub fn heavy_warning(weights: usize) -> Option<String> {
    (weights > HEAVY_WEIGHTS).then(|| format!("Heavy model ({weights} weights): it can use much of a core"))
}

fn read_cab(path: &Path, sample_rate: f32) -> Result<CachedCab, String> {
    let max_seconds = MAX_IR_MS / 1000.0;
    let file = ir::read_wav(path, max_seconds + 0.01)?;
    let truncated = file.seconds() > max_seconds;
    let channels = file.channels.iter().map(|c| ir::resample(c, file.sample_rate, sample_rate)).collect();
    Ok(CachedCab { path: path.to_owned(), sample_rate, ir: Ir { channels, sample_rate }, truncated })
}
