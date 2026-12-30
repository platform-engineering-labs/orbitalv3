//! What the machine is: the `sys` namespace of what a tree was told.
//!
//! It is found, and not kept: a machine is not what it was when a tree was
//! made on it, and a tree is not always on the machine it was made on. So
//! `sys` is read and never set, and is found again each time it is asked
//! for.
//!
//! | Name | Is |
//! | --- | --- |
//! | `cores` | the machine's logical processors |
//! | `memory` | the machine's memory, in bytes |
//! | `cores_limit` | the processors a container is held to, which may be a part of one |
//! | `memory_limit` | the memory a container is held to, in bytes |
//! | `cores_usable` | the lesser of `cores` and `cores_limit`, whole, and at least 1 |
//! | `memory_usable` | the lesser of `memory` and `memory_limit` |
//! | `hostname` | the machine's name |
//! | `fqdn` | the machine's name with its domain, where the machine says one |
//! | `domain` | that domain: what follows the first `.` of `fqdn` |
//! | `os`, `os_version`, `arch` | the system that is running |
//!
//! The two limits are there only where there is one, and so is `domain`.

use super::Setting;

/// The namespace of what the machine is.
pub const SYS: &str = "sys";

/// What a container is held to, where it is held to anything.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limits {
    /// Processors, which may be a part of one.
    pub cores: Option<f64>,
    /// Memory, in bytes.
    pub memory: Option<u64>,
}

/// A memory limit at or over this is none: what the first version of
/// cgroups says where nothing is set is near the most a number can be.
const NO_MEMORY_LIMIT: u64 = 1 << 62;

/// What the process is held to by Linux's cgroups, of either version, read
/// from the files they are: `read` gives what is in the file at a whole
/// path, or nothing where there is none.
///
/// - The cgroup the process is in is what `/proc/self/cgroup` says, and it
///   is held to the least of what that cgroup and each one above it is held
///   to.
/// - **Version 2** is where `/sys/fs/cgroup/cgroup.controllers` is: the
///   cgroup is the line `0::<path>`, memory is `memory.max`, and processors
///   are `cpu.max`, a quota and a period. `max` is no limit.
/// - **Version 1** is otherwise: memory is `memory.limit_in_bytes` under
///   `/sys/fs/cgroup/memory`, in the cgroup the line with `memory` names,
///   and processors are `cpu.cfs_quota_us` over `cpu.cfs_period_us` under
///   `/sys/fs/cgroup/cpu`, or `/sys/fs/cgroup/cpu,cpuacct`, in the cgroup
///   the line with `cpu` names. A quota that is not over 0 is no limit.
///
/// What cannot be read, or is not a number, is no limit.
pub fn limits(read: &dyn Fn(&str) -> Option<String>) -> Limits {
    let Some(membership) = read("/proc/self/cgroup") else {
        return Limits::default();
    };
    // each line is `id:controllers:path`
    let lines: Vec<(&str, &str, &str)> = membership
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, ':');
            Some((parts.next()?, parts.next()?, parts.next()?))
        })
        .collect();
    // the cgroup at a path and each one above it, down to the root
    let above = |path: &str| -> Vec<String> {
        let mut at: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let mut all = Vec::new();
        loop {
            all.push(at.iter().map(|part| format!("/{part}")).collect::<String>());
            if at.pop().is_none() {
                break;
            }
        }
        all
    };
    let number = |text: Option<String>| text?.trim().parse::<i64>().ok();
    let least_memory = |found: Vec<u64>| found.into_iter().min();
    let least_cores = |found: Vec<f64>| {
        found
            .into_iter()
            .fold(None, |least: Option<f64>, one| match least {
                Some(least) if least <= one => Some(least),
                _ => Some(one),
            })
    };

    if read("/sys/fs/cgroup/cgroup.controllers").is_some() {
        let path = lines
            .iter()
            .find(|(id, controllers, _)| *id == "0" && controllers.is_empty())
            .map_or("/", |(_, _, path)| *path);
        let (mut memory, mut cores) = (Vec::new(), Vec::new());
        for cgroup in above(path) {
            let base = format!("/sys/fs/cgroup{cgroup}");
            if let Some(bytes) = number(read(&format!("{base}/memory.max")))
                && let Ok(bytes) = u64::try_from(bytes)
                && bytes < NO_MEMORY_LIMIT
            {
                memory.push(bytes);
            }
            if let Some(said) = read(&format!("{base}/cpu.max")) {
                let mut parts = said.split_whitespace();
                let quota = parts.next().and_then(|quota| quota.parse::<i64>().ok());
                let period = parts.next().and_then(|period| period.parse::<i64>().ok());
                if let (Some(quota), Some(period)) = (quota, period.or(Some(100_000)))
                    && quota > 0
                    && period > 0
                {
                    cores.push(quota as f64 / period as f64);
                }
            }
        }
        return Limits {
            cores: least_cores(cores),
            memory: least_memory(memory),
        };
    }

    let of = |controller: &str| -> &str {
        lines
            .iter()
            .find(|(_, controllers, _)| controllers.split(',').any(|one| one == controller))
            .map_or("/", |(_, _, path)| *path)
    };
    let mut memory = Vec::new();
    for cgroup in above(of("memory")) {
        let file = format!("/sys/fs/cgroup/memory{cgroup}/memory.limit_in_bytes");
        if let Some(bytes) = number(read(&file))
            && let Ok(bytes) = u64::try_from(bytes)
            && bytes < NO_MEMORY_LIMIT
        {
            memory.push(bytes);
        }
    }
    let mut cores = Vec::new();
    // the two controllers are kept together, under one name or the other
    let base = match read("/sys/fs/cgroup/cpu/cpu.cfs_period_us") {
        Some(_) => "/sys/fs/cgroup/cpu",
        None => "/sys/fs/cgroup/cpu,cpuacct",
    };
    for cgroup in above(of("cpu")) {
        let quota = number(read(&format!("{base}{cgroup}/cpu.cfs_quota_us")));
        let period = number(read(&format!("{base}{cgroup}/cpu.cfs_period_us")));
        if let (Some(quota), Some(period)) = (quota, period.or(Some(100_000)))
            && quota > 0
            && period > 0
        {
            cores.push(quota as f64 / period as f64);
        }
    }
    Limits {
        cores: least_cores(cores),
        memory: least_memory(memory),
    }
}

/// What the machine is.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    /// The machine's logical processors.
    pub cores: u64,
    /// The machine's memory, in bytes.
    pub memory: u64,
    pub limits: Limits,
    pub hostname: String,
    /// The machine's name with its domain: see [`fqdn`].
    pub fqdn: String,
    /// The system that is running: `linux` or `darwin`.
    pub os: String,
    /// Its version: the kernel's release on Linux, and the version of
    /// macOS on a Mac.
    pub os_version: String,
    /// `arm64` or `x8664`.
    pub arch: String,
}

/// A number that may be no integer, as a setting has one: in full, and with
/// its fraction.
fn decimal(number: f64) -> String {
    let written = number.to_string();
    match written.contains('.') {
        true => written,
        false => format!("{written}.0"),
    }
}

impl Facts {
    /// The processors that can be used: the lesser of the machine's and
    /// what a container is held to, whole, and at least 1.
    pub fn cores_usable(&self) -> u64 {
        match self.limits.cores {
            Some(limit) if limit < self.cores as f64 => (limit.floor() as u64).max(1),
            _ => self.cores.max(1),
        }
    }

    /// The machine's domain, where it has one: what follows the first `.`
    /// of its name with its domain.
    pub fn domain(&self) -> Option<&str> {
        self.fqdn
            .split_once('.')
            .map(|(_, domain)| domain)
            .filter(|domain| !domain.is_empty())
    }

    /// The memory that can be used: the lesser of the machine's and what a
    /// container is held to.
    pub fn memory_usable(&self) -> u64 {
        match self.limits.memory {
            Some(limit) => limit.min(self.memory),
            None => self.memory,
        }
    }

    /// The facts as the settings of the `sys` namespace, in the order of
    /// their names.
    pub fn settings(&self) -> Vec<Setting> {
        let one = |name: &str, kind: &str, value: String| Setting {
            name: name.to_string(),
            kind: kind.to_string(),
            value,
        };
        let mut all = vec![
            one("arch", "String", self.arch.clone()),
            one("cores", "Int", self.cores.to_string()),
            one("cores_usable", "Int", self.cores_usable().to_string()),
            one("fqdn", "String", self.fqdn.clone()),
            one("hostname", "String", self.hostname.clone()),
            one("memory", "Int", self.memory.to_string()),
            one("memory_usable", "Int", self.memory_usable().to_string()),
            one("os", "String", self.os.clone()),
            one("os_version", "String", self.os_version.clone()),
        ];
        if let Some(domain) = self.domain() {
            all.push(one("domain", "String", domain.to_string()));
        }
        if let Some(limit) = self.limits.cores {
            all.push(one("cores_limit", "Float", decimal(limit)));
        }
        if let Some(limit) = self.limits.memory {
            all.push(one("memory_limit", "Int", limit.to_string()));
        }
        all.sort();
        all
    }

    /// Find what this machine is. What cannot be found is 0, or nothing:
    /// nothing here fails.
    pub fn gather() -> Facts {
        let file = |path: &str| -> Option<String> {
            std::fs::read_to_string(path)
                .ok()
                .map(|text| text.trim().to_string())
        };
        let os = match std::env::consts::OS {
            "macos" => "darwin",
            other => other,
        };
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            "x86_64" => "x8664",
            other => other,
        };
        let (cores, memory, os_version) = machine(&file);
        Facts {
            // what the system will run at once is the least that is so
            cores: cores
                .or_else(|| {
                    std::thread::available_parallelism()
                        .ok()
                        .map(|count| count.get() as u64)
                })
                .unwrap_or(0),
            memory: memory.unwrap_or(0),
            limits: limits(&file),
            fqdn: fqdn(
                &hostname(),
                file("/etc/hosts").as_deref(),
                file("/etc/resolv.conf").as_deref(),
            ),
            hostname: hostname(),
            os: os.to_string(),
            os_version: os_version.unwrap_or_default(),
            arch: arch.to_string(),
        }
    }
}

/// A machine's name with its domain, from what the machine itself says:
/// its name, its `/etc/hosts` and its `/etc/resolv.conf`. Nothing is looked
/// up, so it is the same with no network, and is not always what a lookup
/// of the name would give.
///
/// 1. A name with a `.` in it has its domain already, and is it.
/// 2. Otherwise, where a line of `hosts` has the name among its names, the
///    first name on that line that is the name and then a `.` and more.
/// 3. Otherwise, where `resolv` says a domain, the name, a `.` and it: the
///    domain is what follows `domain`, or the first of what follows
///    `search`, on whichever such line is last.
/// 4. Otherwise the name alone.
///
/// Names are compared without regard to case. What follows a `#` on a line
/// is not read, and a `.` at the end of a domain is left off.
pub fn fqdn(hostname: &str, hosts: Option<&str>, resolv: Option<&str>) -> String {
    if hostname.is_empty() || hostname.contains('.') {
        return hostname.to_string();
    }
    let said = |line: &str| -> String { line.split('#').next().unwrap_or_default().to_string() };
    let qualified = format!("{}.", hostname.to_ascii_lowercase());
    for line in hosts.unwrap_or_default().lines() {
        let line = said(line);
        let names: Vec<&str> = line.split_whitespace().skip(1).collect();
        if !names.iter().any(|name| name.eq_ignore_ascii_case(hostname)) {
            continue;
        }
        let whole = names.iter().find(|name| {
            name.len() > qualified.len() && name.to_ascii_lowercase().starts_with(&qualified)
        });
        if let Some(whole) = whole {
            return whole.trim_end_matches('.').to_string();
        }
    }
    let mut domain = None;
    for line in resolv.unwrap_or_default().lines() {
        let line = said(line);
        let mut words = line.split_whitespace();
        if matches!(words.next(), Some("domain" | "search")) {
            domain = words
                .next()
                .map(|first| first.trim_end_matches('.').to_string());
        }
    }
    match domain.filter(|domain| !domain.is_empty()) {
        Some(domain) => format!("{hostname}.{domain}"),
        None => hostname.to_string(),
    }
}

/// How many processors a list of them is: `0-3,8-11` is eight.
pub fn listed(list: &str) -> Option<u64> {
    let mut count = 0;
    for range in list.trim().split(',').filter(|range| !range.is_empty()) {
        let (first, last) = match range.split_once('-') {
            Some((first, last)) => (first.parse::<u64>().ok()?, last.parse::<u64>().ok()?),
            None => {
                let one = range.parse::<u64>().ok()?;
                (one, one)
            }
        };
        count += last.checked_sub(first)? + 1;
    }
    (count > 0).then_some(count)
}

/// The machine's memory, of what `/proc/meminfo` has.
pub fn meminfo_total(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kibibytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kibibytes.checked_mul(1024)
}

/// The machine's processors, its memory and its system's version.
#[cfg(target_os = "linux")]
fn machine(file: &dyn Fn(&str) -> Option<String>) -> (Option<u64>, Option<u64>, Option<String>) {
    (
        file("/sys/devices/system/cpu/online").and_then(|list| listed(&list)),
        file("/proc/meminfo").and_then(|meminfo| meminfo_total(&meminfo)),
        file("/proc/sys/kernel/osrelease"),
    )
}

#[cfg(target_os = "macos")]
fn machine(_: &dyn Fn(&str) -> Option<String>) -> (Option<u64>, Option<u64>, Option<String>) {
    /// What the system says under a name, as the bytes it is.
    fn said(name: &str) -> Option<Vec<u8>> {
        let name = std::ffi::CString::new(name).ok()?;
        let mut size: libc::size_t = 0;
        // SAFETY: asked for the size alone, with nowhere to write
        let failed = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if failed != 0 || size == 0 {
            return None;
        }
        let mut buffer = vec![0u8; size];
        // SAFETY: the buffer is of the size that was said, and is said to be
        let failed = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                buffer.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (failed == 0).then(|| {
            buffer.truncate(size);
            buffer
        })
    }
    let number = |name: &str| -> Option<u64> {
        let bytes = said(name)?;
        match bytes.len() {
            4 => Some(u64::from(u32::from_ne_bytes(bytes.try_into().ok()?))),
            8 => Some(u64::from_ne_bytes(bytes.try_into().ok()?)),
            _ => None,
        }
    };
    let text = |name: &str| -> Option<String> {
        let bytes = said(name)?;
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(bytes.len());
        String::from_utf8(bytes[..end].to_vec()).ok()
    };
    (
        number("hw.logicalcpu"),
        number("hw.memsize"),
        text("kern.osproductversion"),
    )
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn machine(_: &dyn Fn(&str) -> Option<String>) -> (Option<u64>, Option<u64>, Option<String>) {
    (None, None, None)
}

/// The machine's name, or nothing where it has none that can be read.
fn hostname() -> String {
    let mut buffer = vec![0u8; 256];
    // SAFETY: the buffer is of the length that is said
    let failed = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    if failed != 0 {
        return String::new();
    }
    let end = buffer
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(buffer.len());
    String::from_utf8_lossy(&buffer[..end]).into_owned()
}
