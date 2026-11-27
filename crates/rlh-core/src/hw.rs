//! 本机硬件检测（Windows：WMI/CIM）。只做识别，不做判断；判断由方案（A2A）给出。

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gpu {
    pub name: String,
    pub vendor: String,
    pub vendor_id: Option<String>,
    pub device_id: Option<String>,
    pub driver_version: Option<String>,
    /// 显存（注册表 HardwareInformation.qwMemorySize）；APU 为驱动划出的专用部分
    #[serde(default)]
    pub memory_gb: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hardware {
    pub os: String,
    pub cpu: Option<String>,
    pub ram_gb: Option<f64>,
    pub gpus: Vec<Gpu>,
    /// 本程序数据目录所在盘的剩余空间
    #[serde(default)]
    pub disk_free_gb: Option<f64>,
}

impl Hardware {
    pub fn has_amd_gpu(&self) -> bool {
        self.gpus.iter().any(|g| g.vendor == "AMD")
    }
}

pub fn vendor_name(id: &str) -> &'static str {
    match id.to_ascii_uppercase().as_str() {
        "1002" => "AMD",
        "10DE" => "NVIDIA",
        "8086" => "Intel",
        _ => "其他",
    }
}

fn pci_field(pnp: &str, key: &str) -> Option<String> {
    let up = pnp.to_ascii_uppercase();
    let i = up.find(key)? + key.len();
    up.get(i..i + 4).map(str::to_string)
}

#[cfg(windows)]
pub fn detect() -> Result<Hardware> {
    use crate::proc::run_capture;
    let script = "$ErrorActionPreference='Stop';\
        [Console]::OutputEncoding=[Text.Encoding]::UTF8;\
        $g=@(Get-CimInstance Win32_VideoController | Select-Object Name,PNPDeviceID,DriverVersion);\
        $c=(Get-CimInstance Win32_Processor | Select-Object -First 1).Name;\
        $m=(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory;\
        $o=(Get-CimInstance Win32_OperatingSystem).Caption;\
        $v=@(Get-ChildItem 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}' -ErrorAction SilentlyContinue | ForEach-Object { $p=Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue; if($p.MatchingDeviceId){[pscustomobject]@{id=$p.MatchingDeviceId;mem=$p.'HardwareInformation.qwMemorySize'}} });\
        $d=(Get-Item $env:LOCALAPPDATA).PSDrive.Free;\
        [pscustomobject]@{gpus=$g;cpu=$c;ram=$m;os=$o;vram=$v;free=$d} | ConvertTo-Json -Depth 4 -Compress";
    let out = run_capture(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", script],
    )?;
    let v: serde_json::Value = serde_json::from_str(out.trim())?;
    let mut gpus = Vec::new();
    let list = match &v["gpus"] {
        serde_json::Value::Array(a) => a.clone(),
        serde_json::Value::Null => vec![],
        other => vec![other.clone()],
    };
    let vram = match &v["vram"] {
        serde_json::Value::Array(a) => a.clone(),
        serde_json::Value::Null => vec![],
        other => vec![other.clone()],
    };
    let gb = |b: f64| (b / 1024f64.powi(3) * 10.0).round() / 10.0;
    for g in list {
        let pnp = g["PNPDeviceID"].as_str().unwrap_or_default();
        let ven = pci_field(pnp, "VEN_");
        let dev = pci_field(pnp, "DEV_");
        let memory_gb = vram
            .iter()
            .find(|r| {
                let id = r["id"].as_str().unwrap_or_default();
                pci_field(id, "VEN_") == ven && pci_field(id, "DEV_") == dev
            })
            .and_then(|r| r["mem"].as_f64())
            .filter(|b| *b > 0.0)
            .map(gb);
        gpus.push(Gpu {
            name: g["Name"].as_str().unwrap_or_default().trim().to_string(),
            vendor: ven.as_deref().map(vendor_name).unwrap_or("其他").to_string(),
            vendor_id: ven,
            device_id: dev,
            driver_version: g["DriverVersion"].as_str().map(str::to_string),
            memory_gb,
        });
    }
    Ok(Hardware {
        os: v["os"].as_str().unwrap_or("Windows").to_string(),
        cpu: v["cpu"].as_str().map(|s| s.trim().to_string()),
        ram_gb: v["ram"].as_f64().map(gb),
        gpus,
        disk_free_gb: v["free"].as_f64().map(gb),
    })
}

#[cfg(not(windows))]
pub fn detect() -> Result<Hardware> {
    Ok(Hardware {
        os: std::env::consts::OS.to_string(),
        cpu: None,
        ram_gb: None,
        gpus: vec![],
        disk_free_gb: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_pci() {
        let p = r"PCI\VEN_1002&DEV_1586&SUBSYS_00000000&REV_C1\4&1";
        assert_eq!(pci_field(p, "VEN_").as_deref(), Some("1002"));
        assert_eq!(pci_field(p, "DEV_").as_deref(), Some("1586"));
        assert_eq!(vendor_name("1002"), "AMD");
    }
}
