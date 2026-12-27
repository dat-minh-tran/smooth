//! CPU & GPU temperatures and power draw, using documented Windows APIs without administrator rights:
//! - NVIDIA GPUs via `nvml.dll` (temperature, watts, utilization, VRAM);
//! - CPU package power via Windows `pdh.dll` (`Energy Meter` RAPL counters);
//! - Battery discharge/charge watts via `powrprof.dll` (`SystemBatteryState`);
//! - CPU temperature via Core Temp / HWiNFO documented shared memory or PDH Thermal Zone counters.
use std::ffi::c_void;
use std::ptr::null_mut;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Power::*;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sensors {
    /// CPU package temperature in °C, when a sensor source provides it.
    pub cpu_temp: Option<f32>,
    /// CPU package power draw in watts.
    pub cpu_watts: Option<f32>,
    /// Short GPU name (e.g. "RTX 3070 Laptop GPU").
    pub gpu_name: String,
    /// GPU load, 0–1.
    pub gpu_load: Option<f32>,
    /// GPU temperature in °C.
    pub gpu_temp: Option<f32>,
    /// GPU power draw in watts.
    pub gpu_watts: Option<f32>,
    pub gpu_mem_used: u64,
    pub gpu_mem_total: u64,
    /// Battery net power rate in watts: negative when discharging, positive when charging.
    pub battery_watts: Option<f32>,
}

impl Sensors {
    /// Combined CPU + GPU watts when at least one is known.
    pub fn total_watts(&self) -> Option<f32> {
        match (self.cpu_watts, self.gpu_watts) {
            (Some(c), Some(g)) => Some(c + g),
            (Some(c), None) => Some(c),
            (None, Some(g)) => Some(g),
            (None, None) => None,
        }
    }
}

#[derive(Default)]
pub struct Reader {
    nvml: Option<Nvml>,
    pdh: Option<Pdh>,
    inited: bool,
}

impl Reader {
    pub fn sample(&mut self) -> Sensors {
        if !self.inited {
            self.inited = true;
            self.nvml = Nvml::open();
            self.pdh = Pdh::open();
        }
        let mut s = Sensors::default();
        if let Some(n) = &self.nvml {
            n.read(&mut s);
        }
        if let Some(p) = &mut self.pdh {
            p.read(&mut s);
        }
        if s.cpu_temp.is_none() {
            s.cpu_temp = core_temp_shm();
        }
        if s.cpu_temp.is_none() || s.cpu_watts.is_none() {
            let (t, w) = hwinfo_shm();
            if s.cpu_temp.is_none() {
                s.cpu_temp = t;
            }
            if s.cpu_watts.is_none() {
                s.cpu_watts = w;
            }
        }
        s.battery_watts = battery_watts();
        s
    }
}

// --- NVIDIA NVML (nvml.dll) ---

#[repr(C)]
#[derive(Default)]
struct NvmlUtil {
    gpu: u32,
    memory: u32,
}
#[repr(C)]
#[derive(Default)]
struct NvmlMem {
    total: u64,
    free: u64,
    used: u64,
}

type NvmlInit = unsafe extern "C" fn() -> i32;
type NvmlShutdown = unsafe extern "C" fn() -> i32;
type NvmlGetHandle = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type NvmlGetName = unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32;
type NvmlGetTemp = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type NvmlGetPower = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type NvmlGetUtil = unsafe extern "C" fn(*mut c_void, *mut NvmlUtil) -> i32;
type NvmlGetMem = unsafe extern "C" fn(*mut c_void, *mut NvmlMem) -> i32;

struct Nvml {
    _lib: HMODULE,
    dev: *mut c_void,
    name: String,
    shutdown: Option<NvmlShutdown>,
    temp: Option<NvmlGetTemp>,
    power: Option<NvmlGetPower>,
    util: Option<NvmlGetUtil>,
    mem: Option<NvmlGetMem>,
}
unsafe impl Send for Nvml {}

impl Nvml {
    fn open() -> Option<Self> {
        unsafe {
            let lib = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).or_else(|_| LoadLibraryW(w!(r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll"))).ok()?;
            let init: NvmlInit = std::mem::transmute(GetProcAddress(lib, s!("nvmlInit_v2"))?);
            if init() != 0 {
                let _ = FreeLibrary(lib);
                return None;
            }
            let shutdown: Option<NvmlShutdown> = GetProcAddress(lib, s!("nvmlShutdown")).map(|f| std::mem::transmute(f));
            let get_handle: NvmlGetHandle = std::mem::transmute(GetProcAddress(lib, s!("nvmlDeviceGetHandleByIndex_v2"))?);
            let mut dev: *mut c_void = null_mut();
            if get_handle(0, &mut dev) != 0 || dev.is_null() {
                if let Some(s) = shutdown {
                    let _ = s();
                }
                let _ = FreeLibrary(lib);
                return None;
            }
            let mut name = String::new();
            if let Some(f) = GetProcAddress(lib, s!("nvmlDeviceGetName")) {
                let f: NvmlGetName = std::mem::transmute(f);
                let mut buf = [0u8; 96];
                if f(dev, buf.as_mut_ptr(), buf.len() as u32) == 0 {
                    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                    name = short_gpu_name(&String::from_utf8_lossy(&buf[..end]));
                }
            }
            Some(Self {
                _lib: lib,
                dev,
                name,
                shutdown,
                temp: GetProcAddress(lib, s!("nvmlDeviceGetTemperature")).map(|f| std::mem::transmute(f)),
                power: GetProcAddress(lib, s!("nvmlDeviceGetPowerUsage")).map(|f| std::mem::transmute(f)),
                util: GetProcAddress(lib, s!("nvmlDeviceGetUtilizationRates")).map(|f| std::mem::transmute(f)),
                mem: GetProcAddress(lib, s!("nvmlDeviceGetMemoryInfo")).map(|f| std::mem::transmute(f)),
            })
        }
    }
    fn read(&self, out: &mut Sensors) {
        out.gpu_name = self.name.clone();
        unsafe {
            if let Some(f) = self.temp {
                let mut t = 0u32;
                if f(self.dev, 0, &mut t) == 0 && (1..150).contains(&t) {
                    out.gpu_temp = Some(t as f32);
                }
            }
            if let Some(f) = self.power {
                let mut mw = 0u32;
                if f(self.dev, &mut mw) == 0 && mw < 2_000_000 {
                    out.gpu_watts = Some(mw as f32 / 1000.0);
                }
            }
            if let Some(f) = self.util {
                let mut u = NvmlUtil::default();
                if f(self.dev, &mut u) == 0 && u.gpu <= 100 {
                    out.gpu_load = Some(u.gpu as f32 / 100.0);
                }
            }
            if let Some(f) = self.mem {
                let mut m = NvmlMem::default();
                if f(self.dev, &mut m) == 0 && m.total > 0 {
                    out.gpu_mem_used = m.used;
                    out.gpu_mem_total = m.total;
                }
            }
        }
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        unsafe {
            if let Some(s) = self.shutdown {
                let _ = s();
            }
            let _ = FreeLibrary(self._lib);
        }
    }
}

fn short_gpu_name(raw: &str) -> String {
    let s = raw.trim();
    s.strip_prefix("NVIDIA GeForce ").or_else(|| s.strip_prefix("NVIDIA ")).unwrap_or(s).to_string()
}

// --- Windows PDH (pdh.dll): Energy Meter RAPL CPU watts & Thermal Zone fallback ---

#[repr(C)]
#[derive(Default)]
struct PdhFmtDouble {
    status: u32,
    val: f64,
}

type PdhOpenQueryW = unsafe extern "system" fn(*const u16, usize, *mut *mut c_void) -> u32;
type PdhAddEnglishCounterW = unsafe extern "system" fn(*mut c_void, *const u16, usize, *mut *mut c_void) -> u32;
type PdhCollectQueryData = unsafe extern "system" fn(*mut c_void) -> u32;
type PdhGetFormattedCounterValue = unsafe extern "system" fn(*mut c_void, u32, *mut u32, *mut PdhFmtDouble) -> u32;
type PdhCloseQuery = unsafe extern "system" fn(*mut c_void) -> u32;

const PDH_FMT_DOUBLE: u32 = 0x0000_0200;

struct Pdh {
    _lib: HMODULE,
    query: *mut c_void,
    cpu_power: *mut c_void,
    thermal: *mut c_void,
    thermal_hp: bool,
    collect: PdhCollectQueryData,
    get_val: PdhGetFormattedCounterValue,
    close: PdhCloseQuery,
}
unsafe impl Send for Pdh {}

impl Pdh {
    fn open() -> Option<Self> {
        unsafe {
            let lib = LoadLibraryExW(w!("pdh.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let open_q: PdhOpenQueryW = std::mem::transmute(GetProcAddress(lib, s!("PdhOpenQueryW"))?);
            let add_c: PdhAddEnglishCounterW = std::mem::transmute(GetProcAddress(lib, s!("PdhAddEnglishCounterW"))?);
            let collect: PdhCollectQueryData = std::mem::transmute(GetProcAddress(lib, s!("PdhCollectQueryData"))?);
            let get_val: PdhGetFormattedCounterValue = std::mem::transmute(GetProcAddress(lib, s!("PdhGetFormattedCounterValue"))?);
            let close: PdhCloseQuery = std::mem::transmute(GetProcAddress(lib, s!("PdhCloseQuery"))?);
            let mut query: *mut c_void = null_mut();
            if open_q(std::ptr::null(), 0, &mut query) != 0 || query.is_null() {
                let _ = FreeLibrary(lib);
                return None;
            }
            let add = |path: &str| -> *mut c_void {
                let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
                let mut c: *mut c_void = null_mut();
                if add_c(query, wide.as_ptr(), 0, &mut c) == 0 {
                    c
                } else {
                    null_mut()
                }
            };
            let mut cpu_power = add(r"\Energy Meter(RAPL_Package0_PKG)\Power");
            if cpu_power.is_null() {
                cpu_power = add(r"\Energy Meter(_Total)\Power");
            }
            let mut thermal_hp = true;
            let mut thermal = add(r"\Thermal Zone Information(\_TZ.TZ00)\High Precision Temperature");
            if thermal.is_null() {
                thermal_hp = false;
                thermal = add(r"\Thermal Zone Information(\_TZ.TZ00)\Temperature");
            }
            if cpu_power.is_null() && thermal.is_null() {
                let _ = close(query);
                let _ = FreeLibrary(lib);
                return None;
            }
            // Prime the first sample so the next poll returns a rate immediately.
            let _ = collect(query);
            Some(Self { _lib: lib, query, cpu_power, thermal, thermal_hp, collect, get_val, close })
        }
    }
    fn read(&mut self, out: &mut Sensors) {
        unsafe {
            if (self.collect)(self.query) != 0 {
                return;
            }
            if !self.cpu_power.is_null() {
                let mut v = PdhFmtDouble::default();
                let mut kind = 0u32;
                if (self.get_val)(self.cpu_power, PDH_FMT_DOUBLE, &mut kind, &mut v) == 0 && v.status == 0 && v.val > 0.0 && v.val < 1_000_000.0 {
                    out.cpu_watts = Some((v.val / 1000.0) as f32);
                }
            }
            if !self.thermal.is_null() {
                let mut v = PdhFmtDouble::default();
                let mut kind = 0u32;
                if (self.get_val)(self.thermal, PDH_FMT_DOUBLE, &mut kind, &mut v) == 0 && v.status == 0 {
                    let c = if self.thermal_hp { v.val / 10.0 - 273.15 } else { v.val - 273.15 };
                    if (5.0..130.0).contains(&c) {
                        out.cpu_temp = Some(c as f32);
                    }
                }
            }
        }
    }
}

impl Drop for Pdh {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.close)(self.query);
            let _ = FreeLibrary(self._lib);
        }
    }
}

// --- Battery discharge / charge power rate via CallNtPowerInformation ---

fn battery_watts() -> Option<f32> {
    let mut s = SYSTEM_BATTERY_STATE::default();
    let status = unsafe { CallNtPowerInformation(SystemBatteryState, None, 0, Some(&mut s as *mut _ as _), size_of::<SYSTEM_BATTERY_STATE>() as u32) };
    let rate = s.Rate as i32;
    if status != STATUS_SUCCESS || !s.BatteryPresent || rate == 0 || rate == i32::MIN {
        return None;
    }
    let w = rate as f32 / 1000.0;
    (w.abs() < 500.0).then_some(w)
}

// --- Core Temp documented shared memory ("CoreTempMappingObject") ---

#[repr(C)]
struct CoreTempShm {
    load: [u32; 256],
    tj_max: [u32; 128],
    core_cnt: u32,
    cpu_cnt: u32,
    temp: [f32; 256],
    vid: f32,
    cpu_speed: f32,
    fsb_speed: f32,
    multiplier: f32,
    cpu_name: [u8; 100],
    fahrenheit: u8,
    delta_to_tj_max: u8,
}

fn core_temp_shm() -> Option<f32> {
    unsafe {
        let h = OpenFileMappingW(FILE_MAP_READ.0, false, w!("CoreTempMappingObject")).ok()?;
        let view = MapViewOfFile(h, FILE_MAP_READ, 0, 0, size_of::<CoreTempShm>());
        let out = if !view.Value.is_null() {
            let d = &*(view.Value as *const CoreTempShm);
            let n = (d.core_cnt as usize).min(256);
            let mut max_c: Option<f32> = None;
            for i in 0..n {
                let mut t = d.temp[i];
                if !t.is_finite() {
                    continue;
                }
                if d.delta_to_tj_max != 0 {
                    t = d.tj_max[0] as f32 - t;
                }
                if d.fahrenheit != 0 {
                    t = (t - 32.0) * 5.0 / 9.0;
                }
                if (5.0..130.0).contains(&t) {
                    max_c = Some(max_c.map_or(t, |m| m.max(t)));
                }
            }
            let _ = UnmapViewOfFile(view);
            max_c
        } else {
            None
        };
        let _ = CloseHandle(h);
        out
    }
}

// --- HWiNFO64 documented shared memory ("Global\\HWiNFO_SENS_SM2") ---

#[repr(C, packed)]
struct HwInfoHeader {
    sig: u32,
    version: u32,
    revision: u32,
    poll_time: i64,
    sensor_off: u32,
    sensor_size: u32,
    sensor_num: u32,
    reading_off: u32,
    reading_size: u32,
    reading_num: u32,
}

#[repr(C, packed)]
struct HwInfoReading {
    kind: u32,
    sensor_idx: u32,
    reading_id: u32,
    label_orig: [u8; 128],
    label_user: [u8; 128],
    unit: [u8; 16],
    value: f64,
    min: f64,
    max: f64,
    avg: f64,
}

fn cstr(bytes: &[u8]) -> &str {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end]).unwrap_or("")
}

fn hwinfo_shm() -> (Option<f32>, Option<f32>) {
    unsafe {
        let Ok(h) = OpenFileMappingW(FILE_MAP_READ.0, false, w!(r"Global\HWiNFO_SENS_SM2")) else { return (None, None) };
        let view = MapViewOfFile(h, FILE_MAP_READ, 0, 0, 0);
        let mut res = (None, None);
        if !view.Value.is_null() {
            let base = view.Value as *const u8;
            let hdr = std::ptr::read_unaligned(base as *const HwInfoHeader);
            // "HWiS"
            if hdr.sig == 0x5369_5748 && hdr.reading_size as usize >= size_of::<HwInfoReading>() && hdr.reading_num <= 4096 {
                let mut best_temp: Option<(u8, f32)> = None;
                let mut best_pwr: Option<f32> = None;
                for i in 0..hdr.reading_num as usize {
                    let off = hdr.reading_off as usize + i * hdr.reading_size as usize;
                    let r = std::ptr::read_unaligned(base.add(off) as *const HwInfoReading);
                    let lbl = cstr(&r.label_orig);
                    let val = r.value as f32;
                    if !val.is_finite() {
                        continue;
                    }
                    // 1 = Temperature (°C), 5 = Power (W)
                    if r.kind == 1 && (5.0..130.0).contains(&val) {
                        let prio = if lbl.eq_ignore_ascii_case("CPU Package") || lbl.eq_ignore_ascii_case("CPU (Tctl/Tdie)") {
                            3
                        } else if lbl.eq_ignore_ascii_case("Core Max") || lbl.contains("CPU Package") {
                            2
                        } else if lbl.eq_ignore_ascii_case("CPU") {
                            1
                        } else {
                            0
                        };
                        if prio > 0 && best_temp.is_none_or(|(p, _)| prio > p) {
                            best_temp = Some((prio, val));
                        }
                    } else if r.kind == 5 && (0.1..500.0).contains(&val) && (lbl.eq_ignore_ascii_case("CPU Package Power") || lbl.eq_ignore_ascii_case("CPU Package")) {
                        best_pwr = Some(val);
                    }
                }
                res = (best_temp.map(|t| t.1), best_pwr);
            }
            let _ = UnmapViewOfFile(view);
        }
        let _ = CloseHandle(h);
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gpu_names_and_total_watts() {
        assert_eq!(short_gpu_name("NVIDIA GeForce RTX 3070 Laptop GPU"), "RTX 3070 Laptop GPU");
        assert_eq!(short_gpu_name("NVIDIA RTX A2000"), "RTX A2000");
        assert_eq!(short_gpu_name("AMD Radeon RX 7900 XTX"), "AMD Radeon RX 7900 XTX");
        let s = Sensors { cpu_watts: Some(20.5), gpu_watts: Some(12.5), ..Default::default() };
        assert_eq!(s.total_watts(), Some(33.0));
        assert_eq!(Sensors::default().total_watts(), None);
    }
}
