//! What a machine is said to be: what a container is held to, read from the
//! files of Linux's cgroups, and the settings of `sys` that come of it.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(all(feature = "tree", unix))]

mod common;

use orbital::tree::{Facts, fqdn, limits, listed, meminfo_total};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// - `limits`: the machine has `cores` and `memory`, and the files are
    ///   `files`, each by its whole path. What is expected is the settings
    ///   of `sys` that are of processors and memory, each `name:type=value`.
    /// - `listed`: how many processors the list `text` is, or `none`.
    /// - `meminfo`: the bytes of memory `/proc/meminfo` with `text` says,
    ///   or `none`.
    /// - `fqdn`: the name with its domain of a machine whose name is `text`,
    ///   with what `files` has of `/etc/hosts` and `/etc/resolv.conf`, and
    ///   after it the settings of `sys` that are of its name, each
    ///   `name:type=value`.
    kind: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    files: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cores: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    memory: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    expect: Vec<String>,
}

impl Case {
    fn run(&self) -> Vec<String> {
        let or_none = |found: Option<u64>| vec![found.map_or("none".into(), |n| n.to_string())];
        let text = self.text.as_deref().unwrap_or_default();
        match self.kind.as_str() {
            "listed" => or_none(listed(text)),
            "meminfo" => or_none(meminfo_total(text)),
            "fqdn" => {
                let file = |path: &str| self.files.get(path).map(String::as_str);
                let whole = fqdn(text, file("/etc/hosts"), file("/etc/resolv.conf"));
                let facts = Facts {
                    cores: 1,
                    memory: 1,
                    limits: Default::default(),
                    hostname: text.to_string(),
                    fqdn: whole.clone(),
                    os: String::new(),
                    os_version: String::new(),
                    arch: String::new(),
                };
                let named = ["domain", "fqdn", "hostname"];
                std::iter::once(whole)
                    .chain(
                        facts
                            .settings()
                            .into_iter()
                            .filter(|one| named.contains(&one.name.as_str()))
                            .map(|one| format!("{}:{}={}", one.name, one.kind, one.value)),
                    )
                    .collect()
            }
            "limits" => {
                let read = |path: &str| self.files.get(path).map(|said| said.trim().to_string());
                let facts = Facts {
                    cores: self.cores.unwrap(),
                    memory: self.memory.unwrap(),
                    limits: limits(&read),
                    hostname: String::new(),
                    fqdn: String::new(),
                    os: String::new(),
                    os_version: String::new(),
                    arch: String::new(),
                };
                facts
                    .settings()
                    .into_iter()
                    .filter(|one| one.name.starts_with("cores") || one.name.starts_with("memory"))
                    .map(|one| format!("{}:{}={}", one.name, one.kind, one.value))
                    .collect()
            }
            other => panic!("unknown kind {other}"),
        }
    }
}

// --- writing a case ---

const GIB: u64 = 1 << 30;

fn held(name: &str, cores: u64, memory: u64, files: &[(&str, &str)], expect: &[&str]) -> Case {
    Case {
        name: name.to_string(),
        kind: "limits".to_string(),
        files: files
            .iter()
            .map(|(path, said)| (path.to_string(), said.to_string()))
            .collect(),
        cores: Some(cores),
        memory: Some(memory),
        text: None,
        expect: expect.iter().map(ToString::to_string).collect(),
    }
}

fn said(name: &str, kind: &str, text: &str, expect: &str) -> Case {
    Case {
        name: name.to_string(),
        kind: kind.to_string(),
        files: BTreeMap::new(),
        cores: None,
        memory: None,
        text: Some(text.to_string()),
        expect: vec![expect.to_string()],
    }
}

/// A case of a machine's name: what it comes to with its domain, and of
/// that its domain, where it has one.
fn named(name: &str, hostname: &str, files: &[(&str, &str)], whole: &str, domain: &str) -> Case {
    let mut expect = vec![whole.to_string()];
    if !domain.is_empty() {
        expect.push(format!("domain:String={domain}"));
    }
    expect.push(format!("fqdn:String={whole}"));
    expect.push(format!("hostname:String={hostname}"));
    Case {
        name: name.to_string(),
        kind: "fqdn".to_string(),
        files: files
            .iter()
            .map(|(path, said)| (path.to_string(), said.to_string()))
            .collect(),
        cores: None,
        memory: None,
        text: Some(hostname.to_string()),
        expect,
    }
}

const HOSTS: &str = "/etc/hosts";
const RESOLV: &str = "/etc/resolv.conf";

const V2: (&str, &str) = ("/sys/fs/cgroup/cgroup.controllers", "cpu memory pids\n");

fn cases() -> Vec<Case> {
    // a machine of 8 processors and 16 GiB, held to nothing
    let free = [
        "cores:Int=8",
        "cores_usable:Int=8",
        "memory:Int=17179869184",
        "memory_usable:Int=17179869184",
    ];
    vec![
        // where there are no cgroups there is no limit: a Mac
        held("no-cgroups-is-no-limit", 8, 16 * GIB, &[], &free),
        // version 2, on a machine: the root has no files of limits
        held(
            "version-2-with-nothing-set",
            8,
            16 * GIB,
            &[
                V2,
                ("/proc/self/cgroup", "0::/user.slice/session-1.scope\n"),
                (
                    "/sys/fs/cgroup/user.slice/session-1.scope/memory.max",
                    "max\n",
                ),
                (
                    "/sys/fs/cgroup/user.slice/session-1.scope/cpu.max",
                    "max 100000\n",
                ),
            ],
            &free,
        ),
        // version 2, in a container: its cgroup is the root it sees
        held(
            "version-2-in-a-container",
            8,
            16 * GIB,
            &[
                V2,
                ("/proc/self/cgroup", "0::/\n"),
                ("/sys/fs/cgroup/memory.max", "2147483648\n"),
                ("/sys/fs/cgroup/cpu.max", "150000 100000\n"),
            ],
            &[
                "cores:Int=8",
                "cores_limit:Float=1.5",
                "cores_usable:Int=1",
                "memory:Int=17179869184",
                "memory_limit:Int=2147483648",
                "memory_usable:Int=2147483648",
            ],
        ),
        // the least of the cgroup and those above it is what holds
        held(
            "the-least-of-those-above-holds",
            8,
            16 * GIB,
            &[
                V2,
                ("/proc/self/cgroup", "0::/a/b\n"),
                ("/sys/fs/cgroup/a/b/memory.max", "8589934592\n"),
                ("/sys/fs/cgroup/a/b/cpu.max", "max 100000\n"),
                ("/sys/fs/cgroup/a/memory.max", "4294967296\n"),
                ("/sys/fs/cgroup/a/cpu.max", "400000 100000\n"),
                ("/sys/fs/cgroup/memory.max", "max\n"),
            ],
            &[
                "cores:Int=8",
                "cores_limit:Float=4.0",
                "cores_usable:Int=4",
                "memory:Int=17179869184",
                "memory_limit:Int=4294967296",
                "memory_usable:Int=4294967296",
            ],
        ),
        // A part of a processor is one that can be used, and a limit over
        // what the machine has is the machine's.
        held(
            "a-part-of-a-processor-and-more-than-there-is",
            2,
            4 * GIB,
            &[
                V2,
                ("/proc/self/cgroup", "0::/\n"),
                ("/sys/fs/cgroup/memory.max", "8589934592\n"),
                ("/sys/fs/cgroup/cpu.max", "25000 100000\n"),
            ],
            &[
                "cores:Int=2",
                "cores_limit:Float=0.25",
                "cores_usable:Int=1",
                "memory:Int=4294967296",
                "memory_limit:Int=8589934592",
                "memory_usable:Int=4294967296",
            ],
        ),
        held(
            "more-processors-than-there-are",
            2,
            4 * GIB,
            &[
                V2,
                ("/proc/self/cgroup", "0::/\n"),
                ("/sys/fs/cgroup/cpu.max", "800000 100000\n"),
            ],
            &[
                "cores:Int=2",
                "cores_limit:Float=8.0",
                "cores_usable:Int=2",
                "memory:Int=4294967296",
                "memory_usable:Int=4294967296",
            ],
        ),
        // the cgroup that is named is not there, as in a container that
        // sees the host's names: the root it sees is what is read
        held(
            "a-cgroup-that-is-not-there-is-read-at-the-root",
            8,
            16 * GIB,
            &[
                V2,
                ("/proc/self/cgroup", "0::/docker/abc\n"),
                ("/sys/fs/cgroup/memory.max", "1073741824\n"),
            ],
            &[
                "cores:Int=8",
                "cores_usable:Int=8",
                "memory:Int=17179869184",
                "memory_limit:Int=1073741824",
                "memory_usable:Int=1073741824",
            ],
        ),
        // version 1: each controller has its own cgroup, and its own files
        held(
            "version-1-in-a-container",
            8,
            16 * GIB,
            &[
                (
                    "/proc/self/cgroup",
                    "12:memory:/\n11:cpu,cpuacct:/\n1:name=systemd:/\n",
                ),
                ("/sys/fs/cgroup/memory/memory.limit_in_bytes", "536870912\n"),
                ("/sys/fs/cgroup/cpu/cpu.cfs_quota_us", "200000\n"),
                ("/sys/fs/cgroup/cpu/cpu.cfs_period_us", "100000\n"),
            ],
            &[
                "cores:Int=8",
                "cores_limit:Float=2.0",
                "cores_usable:Int=2",
                "memory:Int=17179869184",
                "memory_limit:Int=536870912",
                "memory_usable:Int=536870912",
            ],
        ),
        // version 1 with nothing set says a number near the most there is,
        // and a quota of -1
        held(
            "version-1-with-nothing-set",
            8,
            16 * GIB,
            &[
                ("/proc/self/cgroup", "5:memory:/x\n4:cpu,cpuacct:/x\n"),
                (
                    "/sys/fs/cgroup/memory/x/memory.limit_in_bytes",
                    "9223372036854771712\n",
                ),
                ("/sys/fs/cgroup/cpu,cpuacct/x/cpu.cfs_quota_us", "-1\n"),
                ("/sys/fs/cgroup/cpu,cpuacct/x/cpu.cfs_period_us", "100000\n"),
            ],
            &free,
        ),
        // version 1, where the two controllers are under the one name
        held(
            "version-1-with-the-controllers-under-one-name",
            8,
            16 * GIB,
            &[
                ("/proc/self/cgroup", "4:cpu,cpuacct:/x\n"),
                ("/sys/fs/cgroup/cpu,cpuacct/x/cpu.cfs_quota_us", "50000\n"),
                ("/sys/fs/cgroup/cpu,cpuacct/x/cpu.cfs_period_us", "100000\n"),
            ],
            &[
                "cores:Int=8",
                "cores_limit:Float=0.5",
                "cores_usable:Int=1",
                "memory:Int=17179869184",
                "memory_usable:Int=17179869184",
            ],
        ),
        // what is no number is no limit
        held(
            "what-is-no-number-is-no-limit",
            8,
            16 * GIB,
            &[
                V2,
                ("/proc/self/cgroup", "0::/\n"),
                ("/sys/fs/cgroup/memory.max", "lots\n"),
                ("/sys/fs/cgroup/cpu.max", "0 100000\n"),
            ],
            &free,
        ),
        said("processors-in-one-range", "listed", "0-15\n", "16"),
        said(
            "processors-in-ranges-and-alone",
            "listed",
            "0-3,8-11,15",
            "9",
        ),
        said("one-processor", "listed", "0", "1"),
        said("no-processors", "listed", "", "none"),
        said("a-range-that-is-none", "listed", "3-1", "none"),
        said("processors-that-are-no-numbers", "listed", "a-b", "none"),
        said(
            "memory-in-meminfo",
            "meminfo",
            "MemTotal:       16384000 kB\nMemFree:         1000 kB\n",
            "16777216000",
        ),
        said(
            "meminfo-without-it",
            "meminfo",
            "MemFree: 1000 kB\n",
            "none",
        ),
        // a name that has its domain is it, whatever else is said
        named(
            "a-name-with-its-domain-is-it",
            "web-1.example.com",
            &[
                (HOSTS, "10.0.0.5 web-1.other.example web-1\n"),
                (RESOLV, "domain corp.example\n"),
            ],
            "web-1.example.com",
            "example.com",
        ),
        // what the machine's own hosts say of it comes first
        named(
            "the-hosts-say-the-domain",
            "web-1",
            &[
                (
                    HOSTS,
                    "127.0.0.1 localhost\n# 10.0.0.9 web-1.old.example web-1\n10.0.0.5\tweb-1.example.com web-1 # the machine\n",
                ),
                (RESOLV, "search corp.example\n"),
            ],
            "web-1.example.com",
            "example.com",
        ),
        // whichever name of the line it is, and without regard to case
        named(
            "the-whole-name-is-not-the-first-on-the-line",
            "Web-1",
            &[(HOSTS, "10.0.0.5 web-1 WEB-1.Example.Com.\n")],
            "WEB-1.Example.Com",
            "Example.Com",
        ),
        // a line that has the name, and no name that is it and more, says
        // nothing: and a name that only begins as it does is another's
        named(
            "a-line-that-says-no-domain-is-passed-over",
            "web-1",
            &[
                (
                    HOSTS,
                    "127.0.1.1 web-1\n10.0.0.6 web-10.example.com web-10\n10.0.0.7 other.example.com web-1\n",
                ),
                (
                    RESOLV,
                    "nameserver 10.0.0.2\nsearch corp.example lab.example\n",
                ),
            ],
            "web-1.corp.example",
            "corp.example",
        ),
        // the domain is what follows `domain`, or the first of `search`,
        // on whichever of them is last
        named(
            "the-last-of-domain-and-search-holds",
            "web-1",
            &[(RESOLV, "search a.example b.example\ndomain corp.example.\n")],
            "web-1.corp.example",
            "corp.example",
        ),
        named(
            "search-after-domain-holds",
            "web-1",
            &[(
                RESOLV,
                "domain corp.example\n# search x.example\nsearch a.example b.example\n",
            )],
            "web-1.a.example",
            "a.example",
        ),
        // where nothing says a domain, the name alone, and no domain
        named(
            "nothing-says-a-domain",
            "web-1",
            &[
                (HOSTS, "127.0.0.1 localhost\n"),
                (RESOLV, "nameserver 10.0.0.2\nsearch\n"),
            ],
            "web-1",
            "",
        ),
        named("no-files-at-all", "web-1", &[], "web-1", ""),
        named(
            "no-name-at-all",
            "",
            &[(RESOLV, "domain corp.example\n")],
            "",
            "",
        ),
    ]
}

vector_tests!("testdata/vectors/sys.json", Layout::Pretty);
