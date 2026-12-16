use serde_json::Value;
use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use windows::core::{BSTR, VARIANT};
use windows::Win32::Foundation::NO_ERROR;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Power::{
    CallNtPowerInformation, GetSystemPowerStatus, SystemBatteryState, SYSTEM_BATTERY_STATE,
    SYSTEM_POWER_STATUS,
};
use windows::Win32::System::Wmi::{
    IWbemLocator, WbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
    WBEM_INFINITE,
};

const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const CPU_TEMP_DISCOVERY_RETRY_SECS: u64 = 60;
const CPU_TEMP_FAILURES_BEFORE_REDISCOVER: u32 = 3;

#[derive(Debug, Clone)]
pub struct MetricsSnapshot {
    pub download_bytes_per_sec: u64,
    pub cpu_temp_c: Option<f32>,
    pub ac_online: Option<bool>,
    pub battery_rate_mw: Option<i32>,
}

/// Tracks cumulative received octets across active non-loopback, non-filter interfaces.
pub struct NetworkMonitor {
    last_bytes_recv: u64,
    last_time: Instant,
}

impl NetworkMonitor {
    pub fn new() -> Self {
        Self {
            last_bytes_recv: Self::total_bytes_recv(),
            last_time: Instant::now(),
        }
    }

    pub fn sample_bytes_per_sec(&mut self) -> u64 {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_time).as_secs_f64();
        let current = Self::total_bytes_recv();

        let rate = if elapsed > 0.0 && current >= self.last_bytes_recv {
            ((current - self.last_bytes_recv) as f64 / elapsed) as u64
        } else {
            0
        };

        self.last_bytes_recv = current;
        self.last_time = now;
        rate
    }

    fn total_bytes_recv() -> u64 {
        unsafe {
            let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            if GetIfTable2(&mut table) != NO_ERROR || table.is_null() {
                return 0;
            }

            let num_entries = (*table).NumEntries as usize;
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), num_entries);

            let mut total: u64 = 0;
            for row in rows {
                let is_filter = (row.InterfaceAndOperStatusFlags._bitfield & 0x02) != 0;
                if !is_filter
                    && row.Type != IF_TYPE_SOFTWARE_LOOPBACK
                    && row.OperStatus == IfOperStatusUp
                {
                    total = total.saturating_add(row.InOctets);
                }
            }

            FreeMibTable(table as *const c_void);
            total
        }
    }
}

pub fn format_speed(bytes_per_sec: u64) -> String {
    let mbps = (bytes_per_sec as f64 * 8.0) / (1024.0 * 1024.0);
    format!("{mbps:.1}Mb")
}

pub fn read_battery_state() -> (Option<bool>, Option<i32>) {
    unsafe {
        let mut sbs = SYSTEM_BATTERY_STATE::default();
        let status = CallNtPowerInformation(
            SystemBatteryState,
            None,
            0,
            Some((&mut sbs as *mut SYSTEM_BATTERY_STATE).cast::<c_void>()),
            std::mem::size_of::<SYSTEM_BATTERY_STATE>() as u32,
        );
        if status.0 == 0 {
            return (Some(sbs.AcOnLine.as_bool()), Some(sbs.Rate as i32));
        }

        let mut sps = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut sps).is_ok() {
            let plugged = match sps.ACLineStatus {
                1 => Some(true),
                0 => Some(false),
                _ => None,
            };
            return (plugged, None);
        }
    }
    (None, None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TempSource {
    HttpLhm8085,
    HttpOhm8080,
    WmiLhm,
    WmiOhm,
    WmiAcpi,
}

pub struct CpuTempReader {
    source: Option<TempSource>,
    failures: u32,
    next_discovery: Instant,
}

impl CpuTempReader {
    pub fn new() -> Self {
        Self {
            source: None,
            failures: 0,
            next_discovery: Instant::now(),
        }
    }

    pub fn read(&mut self) -> Option<f32> {
        if let Some(src) = self.source {
            if let Some(temp) = Self::read_from(src) {
                self.failures = 0;
                return Some(temp);
            }
            self.failures += 1;
            if self.failures < CPU_TEMP_FAILURES_BEFORE_REDISCOVER {
                return None;
            }
            self.source = None;
        }

        let now = Instant::now();
        if now < self.next_discovery {
            return None;
        }
        self.next_discovery = now + Duration::from_secs(CPU_TEMP_DISCOVERY_RETRY_SECS);

        for src in [
            TempSource::HttpLhm8085,
            TempSource::HttpOhm8080,
            TempSource::WmiLhm,
            TempSource::WmiOhm,
            TempSource::WmiAcpi,
        ] {
            if let Some(temp) = Self::read_from(src) {
                self.source = Some(src);
                self.failures = 0;
                return Some(temp);
            }
        }
        None
    }

    fn read_from(src: TempSource) -> Option<f32> {
        match src {
            TempSource::HttpLhm8085 => Self::read_http_temp(8085),
            TempSource::HttpOhm8080 => Self::read_http_temp(8080),
            TempSource::WmiLhm => Self::read_wmi_sensor(r"root\LibreHardwareMonitor"),
            TempSource::WmiOhm => Self::read_wmi_sensor(r"root\OpenHardwareMonitor"),
            TempSource::WmiAcpi => Self::read_wmi_acpi(),
        }
    }

    fn read_http_temp(port: u16) -> Option<f32> {
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(200)).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));

        let req = format!(
            "GET /data.json HTTP/1.1\r\nHost: localhost:{port}\r\nUser-Agent: WifiMonitorRs/1.0\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).ok()?;

        let mut buf = Vec::with_capacity(16 * 1024);
        stream.read_to_end(&mut buf).ok()?;
        let body_start = buf.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
        let json: Value = serde_json::from_slice(&buf[body_start..]).ok()?;
        Self::extract_temperature(&json, false)
    }

    fn extract_temperature(node: &Value, is_temp_section: bool) -> Option<f32> {
        let text = node.get("Text").and_then(|v| v.as_str()).unwrap_or("");
        let value = node.get("Value").and_then(|v| v.as_str()).unwrap_or("");
        let is_temp = is_temp_section || text.to_ascii_lowercase().contains("temp");

        if is_temp && !value.is_empty() {
            if let Some(first_tok) = value.split_whitespace().next() {
                if let Ok(temp) = first_tok.replace(',', ".").parse::<f32>() {
                    if (10.0..=120.0).contains(&temp) {
                        return Some((temp * 10.0).round() / 10.0);
                    }
                }
            }
        }

        if let Some(children) = node.get("Children").and_then(|v| v.as_array()) {
            for child in children {
                if let Some(temp) = Self::extract_temperature(child, is_temp) {
                    return Some(temp);
                }
            }
        }
        None
    }

    fn read_wmi_sensor(namespace: &str) -> Option<f32> {
        Self::query_wmi(
            namespace,
            "SELECT Name, Parent, Value FROM Sensor WHERE SensorType = 'Temperature'",
            |obj| unsafe {
                let name = Self::get_prop_string(obj, "Name").unwrap_or_default().to_ascii_lowercase();
                let parent = Self::get_prop_string(obj, "Parent").unwrap_or_default().to_ascii_lowercase();
                if name.contains("cpu") || parent.contains("cpu") {
                    if let Some(val) = Self::get_prop_f32(obj, "Value") {
                        return Some((val * 10.0).round() / 10.0);
                    }
                }
                None
            },
        )
    }

    fn read_wmi_acpi() -> Option<f32> {
        Self::query_wmi(
            r"root\cimv2",
            "SELECT HighPrecisionTemperature FROM Win32_PerfRawData_Counters_ThermalZoneInformation",
            |obj| unsafe {
                if let Some(raw) = Self::get_prop_f32(obj, "HighPrecisionTemperature") {
                    let celsius = raw / 10.0 - 273.15;
                    if (10.0..=120.0).contains(&celsius) {
                        return Some((celsius * 10.0).round() / 10.0);
                    }
                }
                None
            },
        )
    }

    fn query_wmi<F>(namespace: &str, query: &str, mut extractor: F) -> Option<f32>
    where
        F: FnMut(&windows::Win32::System::Wmi::IWbemClassObject) -> Option<f32>,
    {
        unsafe {
            let com_hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            let should_uninit = com_hr.is_ok();

            let result = (|| -> Option<f32> {
                let locator: IWbemLocator =
                    CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
                let services = locator
                    .ConnectServer(
                        &BSTR::from(namespace),
                        &BSTR::new(),
                        &BSTR::new(),
                        &BSTR::new(),
                        0,
                        &BSTR::new(),
                        None,
                    )
                    .ok()?;

                let _ = CoSetProxyBlanket(
                    &services,
                    10, // RPC_C_AUTHN_WINNT
                    0,
                    None,
                    RPC_C_AUTHN_LEVEL_CALL,
                    RPC_C_IMP_LEVEL_IMPERSONATE,
                    None,
                    EOAC_NONE,
                );

                let enumerator = services
                    .ExecQuery(
                        &BSTR::from("WQL"),
                        &BSTR::from(query),
                        WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                        None,
                    )
                    .ok()?;

                loop {
                    let mut objs = [None; 1];
                    let mut returned = 0u32;
                    let hr = enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned);
                    if hr.is_err() || returned == 0 {
                        break;
                    }
                    if let Some(ref obj) = objs[0] {
                        if let Some(val) = extractor(obj) {
                            return Some(val);
                        }
                    }
                }
                None
            })();

            if should_uninit {
                CoUninitialize();
            }
            result
        }
    }

    unsafe fn get_prop_string(
        obj: &windows::Win32::System::Wmi::IWbemClassObject,
        name: &str,
    ) -> Option<String> {
        let mut var = VARIANT::default();
        let prop_name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        if obj
            .Get(
                windows::core::PCWSTR(prop_name.as_ptr()),
                0,
                &mut var,
                None,
                None,
            )
            .is_ok()
        {
            if let Ok(bstr) = BSTR::try_from(&var) {
                return Some(bstr.to_string());
            }
        }
        None
    }

    unsafe fn get_prop_f32(
        obj: &windows::Win32::System::Wmi::IWbemClassObject,
        name: &str,
    ) -> Option<f32> {
        let mut var = VARIANT::default();
        let prop_name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        if obj
            .Get(
                windows::core::PCWSTR(prop_name.as_ptr()),
                0,
                &mut var,
                None,
                None,
            )
            .is_ok()
        {
            if let Ok(v) = f64::try_from(&var) {
                return Some(v as f32);
            }
            if let Ok(v) = u32::try_from(&var) {
                return Some(v as f32);
            }
            if let Ok(v) = i32::try_from(&var) {
                return Some(v as f32);
            }
        }
        None
    }
}
