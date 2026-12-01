//! 本机硬件检测（Windows：WMI/CIM；Linux：/proc、/sys 和 lspci）。只做识别，不做判断；判断由方案（A2A）给出。

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gpu {
    pub name: String,
    pub vendor: String,
    pub vendor_id: Option<String>,
    pub device_id: Option<String>,
    pub driver_version: Option<String>,
    /// 显存（Windows：注册表 HardwareInformation.qwMemorySize；Linux：amdgpu 的 mem_info_vram_total）；
    /// APU 为驱动划出的专用部分
    #[serde(default)]
    pub memory_gb: Option<f64>,
    /// Linux：GPU 可用的系统内存上限（amdgpu 的 mem_info_gtt_total，受 ttm 内核参数限制）；Windows 为 None
    #[serde(default)]
    pub gtt_gb: Option<f64>,
    /// Linux：PCI 地址（如 `0000:03:00.0`）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pci_slot: Option<String>,
    /// Linux：ROCm/HIP 设备编号（按 KFD 拓扑节点顺序，HIP_VISIBLE_DEVICES 用的就是它，不一定按 PCI 地址排）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hip_index: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hardware {
    /// 系统名称、版本和内部版本号，如 `Microsoft Windows 11 专业版 10.0.26100`、`Ubuntu 24.04.1 LTS`
    pub os: String,
    /// Linux 内核版本（`uname -r`）；Windows 为 None
    #[serde(default)]
    pub kernel: Option<String>,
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
    /// 已装的相关软件版本（检测不到为 None）。Windows 为 HIP SDK，Linux 为 ROCm
    #[serde(default)]
    pub hip_sdk: Option<String>,
    /// Linux：当前用户能否读写 /dev/kfd（ROCm 需要，通常要在 render、video 组里）；Windows 为 None
    #[serde(default)]
    pub kfd_access: Option<bool>,
    /// Linux：当前用户已在的相关用户组（docker、render、video）；Windows 为 None
    #[serde(default)]
    pub user_groups: Option<Vec<String>>,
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

#[cfg_attr(not(windows), allow(dead_code))]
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
            gtt_gb: None,
            pci_slot: None,
            hip_index: None,
        });
    }
    let text = |k: &str| v[k].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let (free, used) = (v["free"].as_f64(), v["used"].as_f64());
    Ok(Hardware {
        os: text("os").unwrap_or_else(|| "Windows".into()),
        kernel: None,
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
        kfd_access: None,
        user_groups: None,
        docker: text("docker"),
        python: text("python"),
    })
}

#[cfg(not(windows))]
fn read_trim(p: impl AsRef<std::path::Path>) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// 版本号命令的第一行（命令不存在或失败为 None）。
#[cfg(not(windows))]
fn version_of(program: &str, args: &[&str], strip: &str) -> Option<String> {
    let out = crate::proc::run_capture(program, args).ok()?;
    let line = out.lines().next()?.trim();
    let v = line.strip_prefix(strip).unwrap_or(line).split(',').next()?.trim().to_string();
    v.chars().next().filter(char::is_ascii_digit).map(|_| v)
}

/// `/etc/os-release` 的 PRETTY_NAME。
#[cfg(not(windows))]
fn os_name(text: &str) -> Option<String> {
    let mut name = None;
    for l in text.lines() {
        if let Some((k, v)) = l.split_once('=') {
            let v = v.trim().trim_matches('"').to_string();
            match k.trim() {
                "PRETTY_NAME" => return Some(v),
                "NAME" if name.is_none() => name = Some(v),
                _ => {}
            }
        }
    }
    name
}

/// `/proc/cpuinfo`：(型号, 物理核数, 线程数)。
#[cfg(not(windows))]
fn cpu_info(text: &str) -> (Option<String>, Option<u32>, Option<u32>) {
    let (mut model, mut threads) = (None, 0u32);
    let mut cores = std::collections::BTreeSet::new();
    let (mut phys, mut core) = (String::new(), String::new());
    for l in text.lines().chain(std::iter::once("")) {
        let Some((k, v)) = l.split_once(':') else {
            if !core.is_empty() {
                cores.insert((std::mem::take(&mut phys), std::mem::take(&mut core)));
            }
            continue;
        };
        let v = v.trim();
        match k.trim() {
            "processor" => threads += 1,
            "model name" if model.is_none() => model = Some(v.to_string()),
            "physical id" => phys = v.to_string(),
            "core id" => core = v.to_string(),
            _ => {}
        }
    }
    let cores = (!cores.is_empty()).then(|| cores.len() as u32);
    (model, cores, (threads > 0).then_some(threads))
}

/// `/proc/meminfo` 某一项（kB）。
#[cfg(not(windows))]
fn meminfo_kb(text: &str, key: &str) -> Option<f64> {
    text.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
}

/// `lspci -mm -s <槽位>` 的设备名（第 4 个引号字段），如 `Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M]`。
#[cfg(not(windows))]
fn lspci_name(line: &str) -> Option<String> {
    let fields: Vec<&str> = line.split('"').collect();
    // 槽位 "类" "厂商" "设备" ...：引号分隔后设备名在下标 5
    // pci.ids 太旧不认识的新卡只给 `Device 1586`，当作没有名字
    fields.get(5).map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && !s.starts_with("Device "))
}

/// APU 的 CPU 型号里带核显名：`AMD RYZEN AI MAX+ 395 w/ Radeon 8060S` → `AMD Radeon 8060S Graphics`。
#[cfg(not(windows))]
fn apu_gpu_name(cpu: &str) -> Option<String> {
    let g = cpu.split_once(" w/ ")?.1.trim();
    g.to_ascii_lowercase().starts_with("radeon").then(|| format!("AMD {g} Graphics"))
}

/// KFD 拓扑里 GPU 节点的 PCI 地址，按节点号排序：下标就是 HIP 设备编号。
#[cfg(not(windows))]
fn kfd_gpu_slots() -> Vec<String> {
    let Ok(dir) = std::fs::read_dir("/sys/class/kfd/kfd/topology/nodes") else { return vec![] };
    let mut nodes: Vec<(u32, String)> = dir
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let n: u32 = e.file_name().to_str()?.parse().ok()?;
            let props = std::fs::read_to_string(e.path().join("properties")).ok()?;
            let get = |k: &str| props.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(' ')?.trim().parse::<u64>().ok());
            // CPU 节点没有 SIMD
            if get("simd_count").unwrap_or(0) == 0 {
                return None;
            }
            let (loc, dom) = (get("location_id")?, get("domain").unwrap_or(0));
            Some((n, format!("{:04x}:{:02x}:{:02x}.{:x}", dom, loc >> 8, (loc >> 3) & 0x1f, loc & 7)))
        })
        .collect();
    nodes.sort();
    nodes.into_iter().map(|x| x.1).collect()
}

#[cfg(not(windows))]
fn gpus_linux() -> Vec<Gpu> {
    let hip_order = kfd_gpu_slots();
    let mut gpus = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let Ok(dir) = std::fs::read_dir("/sys/class/drm") else { return gpus };
    let mut cards: Vec<_> = dir
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            n.strip_prefix("card").map(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit())).unwrap_or(false)
        })
        .collect();
    cards.sort();
    for card in cards {
        let dev = card.join("device");
        let hex = |f: &str| read_trim(dev.join(f)).map(|v| v.trim_start_matches("0x").to_ascii_uppercase());
        let (Some(ven), Some(did)) = (hex("vendor"), hex("device")) else { continue };
        let slot = std::fs::canonicalize(&dev).ok().and_then(|p| p.file_name()?.to_str().map(str::to_string));
        if let Some(s) = &slot {
            if !seen.insert(s.clone()) {
                continue;
            }
        }
        let driver = std::fs::read_link(dev.join("driver")).ok().and_then(|p| p.file_name()?.to_str().map(str::to_string));
        let name = slot
            .as_deref()
            .and_then(|s| crate::proc::run_capture("lspci", &["-mm", "-s", s]).ok())
            .and_then(|o| o.lines().next().and_then(lspci_name))
            .or_else(|| read_trim(dev.join("product_name")))
            .unwrap_or_else(|| format!("{} GPU {}:{}", vendor_name(&ven), ven.to_ascii_lowercase(), did.to_ascii_lowercase()));
        let gib = |f: &str| {
            read_trim(dev.join(f))
                .and_then(|b| b.parse::<f64>().ok())
                .filter(|b| *b > 0.0)
                .map(|b| (b / 1024f64.powi(3) * 10.0).round() / 10.0)
        };
        let (memory_gb, gtt_gb) = (gib("mem_info_vram_total"), gib("mem_info_gtt_total"));
        let driver_version = match driver.as_deref() {
            Some("amdgpu") => Some(read_trim("/sys/module/amdgpu/version").map(|v| format!("amdgpu {v}")).unwrap_or_else(|| "amdgpu（内核自带）".into())),
            Some(d) => Some(d.to_string()),
            None => None,
        };
        gpus.push(Gpu {
            name,
            vendor: vendor_name(&ven).to_string(),
            vendor_id: Some(ven),
            device_id: Some(did),
            driver_version,
            memory_gb,
            gtt_gb,
            hip_index: slot.as_deref().and_then(|s| hip_order.iter().position(|x| x == s)).map(|i| i as u32),
            pci_slot: slot,
        });
    }
    gpus
}

/// `df -Pk <目录>`：(挂载点, 总 GB, 可用 GB)。
#[cfg(not(windows))]
fn disk_of(path: &std::path::Path) -> Option<(String, f64, f64)> {
    let mut p = path.to_path_buf();
    while !p.exists() {
        p = p.parent()?.to_path_buf();
    }
    let out = crate::proc::run_capture("df", &["-Pk", &p.to_string_lossy()]).ok()?;
    let f: Vec<&str> = out.lines().nth(1)?.split_whitespace().collect();
    let gb = |kb: &str| kb.parse::<f64>().ok().map(|k| (k / 1024f64.powi(2) * 10.0).round() / 10.0);
    Some((f.get(5)?.to_string(), gb(f.get(1)?)?, gb(f.get(3)?)?))
}

#[cfg(not(windows))]
pub fn detect() -> Result<Hardware> {
    let gb = |kb: f64| (kb / 1024f64.powi(2) * 10.0).round() / 10.0;
    let mem = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let (cpu, cpu_cores, cpu_threads) = cpu_info(&std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default());
    let disk = disk_of(&crate::paths::home());
    let kfd = std::path::Path::new("/dev/kfd");
    let gpus = {
        let mut g = gpus_linux();
        // 只有一块 AMD 显卡、名字查不到时，多半是 APU 核显：用 CPU 型号里的核显名
        if let (Some(name), [one]) = (cpu.as_deref().and_then(apu_gpu_name), g.as_mut_slice()) {
            if one.vendor == "AMD" && one.name.starts_with("AMD GPU ") {
                one.name = name;
            }
        }
        // 其余查不到名字的（如 R9700 1002:7551），用内置显卡对照表里的型号
        if let Ok(plan) = crate::plan::Plan::builtin() {
            for x in g.iter_mut().filter(|x| x.name.starts_with("AMD GPU ")) {
                let key = format!("{}:{}", x.vendor_id.as_deref().unwrap_or("").to_ascii_lowercase(), x.device_id.as_deref().unwrap_or("").to_ascii_lowercase());
                if let Some(id) = plan.gpu_ids.get(&key) {
                    let model = id.note.split('（').next().unwrap_or(&id.note).trim();
                    if !model.is_empty() {
                        x.name = format!("AMD {model}");
                    }
                }
            }
        }
        g
    };
    Ok(Hardware {
        os: std::fs::read_to_string("/etc/os-release").ok().as_deref().and_then(os_name).unwrap_or_else(|| "Linux".into()),
        kernel: read_trim("/proc/sys/kernel/osrelease"),
        cpu,
        cpu_cores,
        cpu_threads,
        ram_gb: meminfo_kb(&mem, "MemTotal").map(gb),
        ram_free_gb: meminfo_kb(&mem, "MemAvailable").map(gb),
        gpus,
        disk_path: disk.as_ref().map(|d| d.0.clone()),
        disk_total_gb: disk.as_ref().map(|d| d.1),
        disk_free_gb: disk.as_ref().map(|d| d.2),
        hip_sdk: read_trim("/opt/rocm/.info/version").map(|v| v.split('-').next().unwrap_or(&v).to_string()),
        // 只查权限（access(2)），不打开设备
        kfd_access: kfd.exists().then(|| crate::proc::run_capture("test", &["-r", "/dev/kfd", "-a", "-w", "/dev/kfd"]).is_ok()),
        user_groups: crate::proc::run_capture("id", &["-nG"]).ok().map(|g| {
            g.split_whitespace().filter(|x| matches!(*x, "docker" | "render" | "video")).map(str::to_string).collect()
        }),
        docker: version_of("docker", &["--version"], "Docker version "),
        python: version_of("python3", &["--version"], "Python "),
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

    #[cfg(not(windows))]
    #[test]
    fn parse_linux_files() {
        assert_eq!(os_name("NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\n").as_deref(), Some("Ubuntu 24.04.1 LTS"));
        let cpu = "processor\t: 0\nmodel name\t: AMD Ryzen AI MAX+ 395\nphysical id\t: 0\ncore id\t: 0\n\n\
                   processor\t: 1\nmodel name\t: AMD Ryzen AI MAX+ 395\nphysical id\t: 0\ncore id\t: 0\n\n\
                   processor\t: 2\nmodel name\t: AMD Ryzen AI MAX+ 395\nphysical id\t: 0\ncore id\t: 1\n";
        assert_eq!(cpu_info(cpu), (Some("AMD Ryzen AI MAX+ 395".into()), Some(2), Some(3)));
        assert_eq!(meminfo_kb("MemTotal:       131072000 kB\nMemAvailable:   65536000 kB\n", "MemAvailable"), Some(65536000.0));
        let l = r#"03:00.0 "VGA compatible controller" "Advanced Micro Devices, Inc. [AMD/ATI]" "Navi 31 [Radeon RX 7900 XTX]" -rc8 "Sapphire" "Device 471e""#;
        assert_eq!(lspci_name(l).as_deref(), Some("Navi 31 [Radeon RX 7900 XTX]"));
        assert_eq!(lspci_name(r#"f4:00.0 "Display controller" "Advanced Micro Devices, Inc. [AMD/ATI]" "Device 1586" -rc1 "" """#), None);
        assert_eq!(apu_gpu_name("AMD RYZEN AI MAX+ 395 w/ Radeon 8060S").as_deref(), Some("AMD Radeon 8060S Graphics"));
        assert_eq!(apu_gpu_name("AMD Ryzen 9 7950X 16-Core Processor"), None);
    }
}
