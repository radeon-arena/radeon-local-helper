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
    /// 系统名称、版本和内部版本号，如 `Microsoft Windows 11 专业版 10.0.26100`
    pub os: String,
    pub cpu: Option<String>,
    #[serde(default)]
    pub cpu_cores: Option<u32>,
    #[serde(default)]
    pub cpu_threads: Option<u32>,
    pub ram_gb: Option<f64>,
    #[serde(default)]
    pub ram_free_gb: Option<f64>,
    pub gpus: Vec<Gpu>,
    /// 本程序数据目录（模型、引擎）所在盘
    #[serde(default)]
    pub disk_path: Option<String>,
    #[serde(default)]
    pub disk_total_gb: Option<f64>,
    #[serde(default)]
    pub disk_free_gb: Option<f64>,
    /// 已装的相关软件版本（检测不到为 None）
    #[serde(default)]
    pub hip_sdk: Option<String>,
    #[serde(default)]
    pub docker: Option<String>,
    #[serde(default)]
    pub python: Option<String>,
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
        $cp=Get-CimInstance Win32_Processor | Select-Object -First 1;\
        $m=(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory;\
        $os=Get-CimInstance Win32_OperatingSystem;\
        $o=(\"$($os.Caption) $($os.Version)\").Trim();\
        $v=@(Get-ChildItem 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}' -ErrorAction SilentlyContinue | ForEach-Object { $p=Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue; if($p.MatchingDeviceId){[pscustomobject]@{id=$p.MatchingDeviceId;mem=$p.'HardwareInformation.qwMemorySize'}} });\
        $dr=(Get-Item $env:LOCALAPPDATA).PSDrive;\
        $ErrorActionPreference='Continue';\
        $hip=if($env:HIP_PATH){Split-Path -Leaf $env:HIP_PATH.TrimEnd('\\')}else{$null};\
        $dk=if(Get-Command docker -ErrorAction SilentlyContinue){(docker --version 2>$null) -replace '^Docker version ([^,]+).*','$1'}else{$null};\
        $pc=Get-Command python -ErrorAction SilentlyContinue;\
        $py=if($pc -and $pc.Source -notlike '*WindowsApps*'){(python --version 2>&1 | Out-String).Trim() -replace '^Python ',''}else{$null};\
        if($py -notmatch '^[0-9]'){$py=$null};\
        [pscustomobject]@{gpus=$g;cpu=$cp.Name;cores=$cp.NumberOfCores;threads=$cp.NumberOfLogicalProcessors;ram=$m;ramfree=$os.FreePhysicalMemory;os=$o;vram=$v;root=$dr.Root;free=$dr.Free;used=$dr.Used;hip=$hip;docker=$dk;python=$py} | ConvertTo-Json -Depth 4 -Compress";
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
    let text = |k: &str| v[k].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let (free, used) = (v["free"].as_f64(), v["used"].as_f64());
    Ok(Hardware {
        os: text("os").unwrap_or_else(|| "Windows".into()),
        cpu: text("cpu"),
        cpu_cores: v["cores"].as_u64().map(|n| n as u32),
        cpu_threads: v["threads"].as_u64().map(|n| n as u32),
        ram_gb: v["ram"].as_f64().map(gb),
        // FreePhysicalMemory 以 KB 计
        ram_free_gb: v["ramfree"].as_f64().map(|kb| gb(kb * 1024.0)),
        gpus,
        disk_path: text("root"),
        disk_total_gb: free.zip(used).map(|(f, u)| gb(f + u)),
        disk_free_gb: free.map(gb),
        hip_sdk: text("hip"),
        docker: text("docker"),
        python: text("python"),
    })
}

#[cfg(not(windows))]
pub fn detect() -> Result<Hardware> {
    Ok(Hardware {
        os: std::env::consts::OS.to_string(),
        cpu: None,
        cpu_cores: None,
        cpu_threads: None,
        ram_gb: None,
        ram_free_gb: None,
        gpus: vec![],
        disk_path: None,
        disk_total_gb: None,
        disk_free_gb: None,
        hip_sdk: None,
        docker: None,
        python: None,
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
