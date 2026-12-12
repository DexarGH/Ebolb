use std::ffi::{c_void, CStr};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::core::logging;
use crate::features::{Feature, Frame, GameInfoView};
use crate::game::Snapshot;

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct GameInfo {
    last_sample: Option<Instant>,
    last_log: Option<Instant>,
    cpu_sample: Option<(Instant, Duration)>,
    frames: u32,
    fps: f32,
    cpu_percent: f32,
    memory_mb: f32,
    gpu: GpuSampler,
    gpu_percent: Option<f32>,
    view: Option<GameInfoView>,
}

impl Feature for GameInfo {
    fn name(&self) -> &'static str {
        "game_info"
    }

    fn update(&mut self, config: &Config, world: &Snapshot, frame: &mut Frame) {
        if !config.game_info_enabled {
            return;
        }

        let now = Instant::now();
        self.frames = self.frames.saturating_add(1);

        if self
            .last_sample
            .map_or(true, |last| now.duration_since(last) >= SAMPLE_INTERVAL)
        {
            let elapsed = self
                .last_sample
                .map(|last| now.duration_since(last).as_secs_f32())
                .unwrap_or(0.0);
            self.last_sample = Some(now);
            if elapsed > 0.0 {
                self.fps = (self.frames as f32 / elapsed).min(2000.0);
            }
            self.frames = 0;

            if let Some(cpu) = process_cpu_time() {
                if let Some((previous_time, previous_cpu)) = self.cpu_sample {
                    let elapsed = now.duration_since(previous_time).as_secs_f32();
                    if elapsed > 0.0 {
                        let delta = cpu.saturating_sub(previous_cpu).as_secs_f32();
                        let cores = std::thread::available_parallelism()
                            .map(|count| count.get())
                            .unwrap_or(1) as f32;
                        self.cpu_percent = (delta / elapsed / cores * 100.0).clamp(0.0, 100.0);
                    }
                }
                self.cpu_sample = Some((now, cpu));
            }
            self.memory_mb = memory_mb().unwrap_or(self.memory_mb);
            self.gpu_percent = self.gpu.sample();

            self.view = Some(GameInfoView {
                ping_ms: world.local_ping,
                loss_percent: None,
                fps: self.fps,
                cpu_percent: self.cpu_percent,
                gpu_percent: self.gpu_percent,
                memory_mb: self.memory_mb,
            });

            if self.last_log.map_or(true, |last| {
                now.duration_since(last) >= Duration::from_secs(10)
            }) {
                self.last_log = Some(now);
                logging::info(format!(
                    "game info: ping={:?} cpu={:.1}% gpu={:?} mem={:.0}MB fps={:.0}",
                    world.local_ping, self.cpu_percent, self.gpu_percent, self.memory_mb, self.fps
                ));
            }
        }

        frame.game_info = self.view.clone();
    }
}

fn process_cpu_time() -> Option<Duration> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    if unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut time) } == 0
        && time.tv_sec >= 0
        && time.tv_nsec >= 0
    {
        return Some(Duration::new(time.tv_sec as u64, time.tv_nsec as u32));
    }

    let ticks = cpu_ticks()?;
    Some(Duration::from_secs_f64(ticks as f64 / clock_ticks() as f64))
}

fn cpu_ticks() -> Option<u64> {
    let stat = fs::read_to_string("/proc/self/stat").ok()?;
    let close = stat.rfind(')')?;
    let mut fields = stat.get(close + 1..)?.split_whitespace();
    let user = fields.nth(11)?.parse::<u64>().ok()?;
    let system = fields.next()?.parse::<u64>().ok()?;
    Some(user.saturating_add(system))
}

fn clock_ticks() -> f32 {
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if ticks > 0 {
        ticks as f32
    } else {
        100.0
    }
}

fn memory_mb() -> Option<f32> {
    let statm = fs::read_to_string("/proc/self/statm").ok()?;
    let resident = statm.split_whitespace().nth(1)?.parse::<u64>().ok()?;
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    let page_size = if page_size > 0 {
        page_size as u64
    } else {
        4096
    };
    Some(resident.saturating_mul(page_size) as f32 / (1024.0 * 1024.0))
}

#[derive(Default)]
struct GpuSampler {
    ready: bool,
    amd_path: Option<PathBuf>,
    nvidia_nvml: Option<Nvml>,
    nvidia_smi: Option<Arc<AtomicI32>>,
    value: Option<f32>,
}

impl GpuSampler {
    fn sample(&mut self) -> Option<f32> {
        if !self.ready {
            self.ready = true;
            self.amd_path = amd_busy_path();
            if self.amd_path.is_none() {
                self.nvidia_nvml = Nvml::load();
                if self.nvidia_nvml.is_none() {
                    self.nvidia_smi = nvidia_smi_sampler();
                }
            }
            if let Some(path) = &self.amd_path {
                logging::info(format!("game info: GPU via {}", path.display()));
            } else if self.nvidia_nvml.is_some() {
                logging::info("game info: GPU via NVML");
            } else if self.nvidia_smi.is_some() {
                logging::info("game info: GPU via nvidia-smi");
            } else {
                logging::warn("game info: GPU utilization unavailable");
            }
        }

        if let Some(path) = &self.amd_path {
            if let Ok(text) = fs::read_to_string(path) {
                if let Ok(value) = text.trim().parse::<f32>() {
                    if value.is_finite() {
                        self.value = Some(value.clamp(0.0, 100.0));
                    }
                }
            }
        } else if let Some(nvidia) = &self.nvidia_nvml {
            if let Some(value) = nvidia.sample() {
                self.value = Some(value);
            }
        } else if let Some(nvidia) = &self.nvidia_smi {
            let value = nvidia.load(Ordering::Relaxed);
            if value >= 0 {
                self.value = Some(value as f32);
            }
        }

        self.value
    }
}

#[repr(C)]
#[derive(Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

type NvmlInitFn = unsafe extern "C" fn() -> i32;
type NvmlGetHandleFn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type NvmlGetUtilizationFn = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;

struct Nvml {
    device: *mut c_void,
    get_utilization: NvmlGetUtilizationFn,
}

unsafe impl Send for Nvml {}

impl Nvml {
    fn load() -> Option<Self> {
        let handle = unsafe { open_nvml() }?;
        let init: NvmlInitFn = unsafe { nvml_symbol(handle, c"nvmlInit_v2") }
            .or_else(|| unsafe { nvml_symbol(handle, c"nvmlInit") })?;
        let get_handle: NvmlGetHandleFn =
            unsafe { nvml_symbol(handle, c"nvmlDeviceGetHandleByIndex_v2") }
                .or_else(|| unsafe { nvml_symbol(handle, c"nvmlDeviceGetHandleByIndex") })?;
        let get_utilization: NvmlGetUtilizationFn =
            unsafe { nvml_symbol(handle, c"nvmlDeviceGetUtilizationRates") }?;

        if unsafe { init() } != 0 {
            unsafe { libc::dlclose(handle) };
            return None;
        }

        let mut device = std::ptr::null_mut();
        if unsafe { get_handle(0, &mut device) } != 0 || device.is_null() {
            return None;
        }

        Some(Self {
            device,
            get_utilization,
        })
    }

    fn sample(&self) -> Option<f32> {
        let mut utilization = NvmlUtilization::default();
        if unsafe { (self.get_utilization)(self.device, &mut utilization) } == 0 {
            Some(utilization.gpu as f32)
        } else {
            None
        }
    }
}

unsafe fn open_nvml() -> Option<*mut c_void> {
    for name in [c"libnvidia-ml.so.1", c"libnvidia-ml.so"] {
        let handle = libc::dlopen(name.as_ptr(), libc::RTLD_LAZY);
        if !handle.is_null() {
            return Some(handle);
        }
    }
    None
}

unsafe fn nvml_symbol<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
    let pointer = libc::dlsym(handle, name.as_ptr());
    if pointer.is_null() {
        None
    } else {
        Some(std::mem::transmute_copy(&pointer))
    }
}

fn amd_busy_path() -> Option<PathBuf> {
    for index in 0..8 {
        let path = PathBuf::from(format!(
            "/sys/class/drm/card{index}/device/gpu_busy_percent"
        ));
        if path.exists() {
            return Some(path);
        }
    }
    None
}

fn nvidia_smi_sampler() -> Option<Arc<AtomicI32>> {
    static SAMPLER: OnceLock<Option<Arc<AtomicI32>>> = OnceLock::new();

    SAMPLER
        .get_or_init(|| {
            let present = Path::new("/proc/driver/nvidia/version").exists()
                || nvidia_smi_candidates()
                    .iter()
                    .any(|path| Path::new(*path).is_file());
            if !present {
                return None;
            }

            let value = Arc::new(AtomicI32::new(-1));
            let shared = Arc::clone(&value);
            std::thread::Builder::new()
                .name("ebolb-gpu".to_owned())
                .spawn(move || {
                    let mut warned = false;
                    loop {
                        let next = nvidia_smi_utilization().unwrap_or(-1);
                        if next < 0 && !warned {
                            warned = true;
                            logging::warn("game info: nvidia-smi utilization query failed");
                        }
                        shared.store(next, Ordering::Relaxed);
                        std::thread::sleep(Duration::from_secs(2));
                    }
                })
                .ok()?;
            Some(value)
        })
        .clone()
}

fn nvidia_smi_candidates() -> &'static [&'static str] {
    &[
        "/usr/bin/nvidia-smi",
        "/usr/local/bin/nvidia-smi",
        "/usr/lib/wsl/lib/nvidia-smi",
        "nvidia-smi",
    ]
}

fn nvidia_smi_utilization() -> Option<i32> {
    for candidate in nvidia_smi_candidates() {
        let output = match Command::new(*candidate)
            .args([
                "--query-gpu=utilization.gpu",
                "--format=csv,noheader,nounits",
            ])
            .output()
        {
            Ok(output) if output.status.success() => output,
            _ => continue,
        };
        let value = String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .and_then(|line| line.trim().parse::<f32>().ok())?;
        return Some(value.round().clamp(0.0, 100.0) as i32);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_disabled_by_default() {
        let mut frame = Frame::default();
        GameInfo::default().update(&Config::default(), &Snapshot::default(), &mut frame);
        assert!(frame.game_info.is_none());
    }

    #[test]
    fn publishes_ping_and_process_metrics() {
        let mut config = Config::default();
        config.game_info_enabled = true;
        let world = Snapshot {
            local_ping: Some(42),
            ..Snapshot::default()
        };
        let mut frame = Frame::default();
        let mut feature = GameInfo::default();

        feature.update(&config, &world, &mut frame);
        let view = frame.game_info.as_ref().unwrap();
        assert_eq!(view.ping_ms, Some(42));
        assert!(view.fps >= 0.0);
        assert!(view.cpu_percent >= 0.0);
        assert!(view.loss_percent.is_none());
        assert_eq!(process_cpu_time().map(|_| ()), Some(()));

        feature.update(&config, &world, &mut frame);
        assert!(frame.game_info.as_ref().unwrap().memory_mb > 0.0);
    }

    #[test]
    fn zero_ping_is_valid() {
        let mut config = Config::default();
        config.game_info_enabled = true;
        let world = Snapshot {
            local_ping: Some(0),
            ..Snapshot::default()
        };
        let mut frame = Frame::default();

        GameInfo::default().update(&config, &world, &mut frame);

        assert_eq!(frame.game_info.unwrap().ping_ms, Some(0));
    }
}
