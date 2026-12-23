//! Names, versions, platforms, requirements and the small values of an
//! action, against the rules in `Design.md`.
//!
//! The same cases are the cross-implementation test vectors. After changing
//! the cases, regenerate the files:
//!
//!     cargo test -- --ignored regenerate_vectors

mod common;

use common::Parsed;
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

const T1: &str = "20261221T093000Z";
const T2: &str = "20261221T093001Z";
const T3: &str = "20270101T000000Z";

mod names {
    use super::*;
    use orbital::{Id, Name, PackageName, Reference};

    /// Reading `text` as a `name`, a `package` name, a `reference` or an `id`.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Case {
        name: String,
        kind: String,
        text: String,
        expect: Parsed,
    }

    impl Case {
        fn run(&self) -> Parsed {
            match self.kind.as_str() {
                "name" => Parsed::of(self.text.parse::<Name>()),
                "package" => Parsed::of(self.text.parse::<PackageName>()),
                "reference" => Parsed::of(self.text.parse::<Reference>()),
                "id" => Parsed::of(self.text.parse::<Id>()),
                other => panic!("unknown kind {other}"),
            }
        }
    }

    fn cases() -> Vec<Case> {
        let mut out = Vec::new();
        let mut case = |kind: &str, name: &str, text: &str, expect: Parsed| {
            out.push(Case {
                name: format!("{kind}-{name}"),
                kind: kind.to_string(),
                text: text.to_string(),
                expect,
            });
        };
        let same = |text: &str| Parsed::ok(text);
        let bad = Parsed::err;

        let longest = "a".repeat(64);
        let too_long = "a".repeat(65);
        case("name", "plain", "formae", same("formae"));
        case("name", "one-character", "a", same("a"));
        case("name", "starts-with-a-digit", "0ad", same("0ad"));
        case("name", "every-sign", "lib-x_y.z+1", same("lib-x_y.z+1"));
        case("name", "longest", &longest, same(&longest));
        case("name", "too-long", &too_long, bad("invalid-name"));
        case("name", "empty", "", bad("invalid-name"));
        case("name", "upper-case", "Formae", bad("invalid-name"));
        case("name", "starts-with-a-hyphen", "-x", bad("invalid-name"));
        case("name", "starts-with-a-dot", ".x", bad("invalid-name"));
        case("name", "space", "a b", bad("invalid-name"));
        case("name", "slash", "a/b", bad("invalid-name"));
        case("name", "at-sign", "a@b", bad("invalid-name"));
        case("name", "non-ascii", "café", bad("invalid-name"));
        case("name", "ends-with-a-plus", "g++", same("g++"));
        case(
            "name",
            "ends-with-a-digit",
            "libstdc++6",
            same("libstdc++6"),
        );
        case("name", "ends-with-a-hyphen", "lib-", bad("invalid-name"));
        case(
            "name",
            "ends-with-an-underscore",
            "lib_",
            bad("invalid-name"),
        );
        case("name", "ends-with-a-dot", "lib.", bad("invalid-name"));
        case("name", "ends-with-two-dots", "a..", bad("invalid-name"));

        let full = "platform.engineering/formae";
        case("package", "plain", full, same(full));
        case(
            "package",
            "one-label-publisher",
            "localhost/x",
            same("localhost/x"),
        );
        case(
            "package",
            "publisher-upper-case",
            "Platform.Engineering/formae",
            same(full),
        );
        case(
            "package",
            "publisher-trailing-dot",
            "platform.engineering./formae",
            same(full),
        );
        case(
            "package",
            "publisher-idna",
            "bücher.example/x",
            same("xn--bcher-kva.example/x"),
        );
        case("package", "no-publisher", "formae", bad("invalid-name"));
        case(
            "package",
            "empty-publisher",
            "/formae",
            bad("invalid-domain"),
        );
        case(
            "package",
            "empty-name",
            "platform.engineering/",
            bad("invalid-name"),
        );
        case(
            "package",
            "two-slashes",
            "a.example/b/c",
            bad("invalid-name"),
        );
        case(
            "package",
            "publisher-with-space",
            "exa mple.com/x",
            bad("invalid-domain"),
        );
        case(
            "package",
            "publisher-label-hyphen",
            "-a.example/x",
            bad("invalid-domain"),
        );
        case(
            "package",
            "name-upper-case",
            "platform.engineering/Formae",
            bad("invalid-name"),
        );
        case("package", "empty", "", bad("invalid-name"));

        case("reference", "short", "formae", same("formae"));
        case("reference", "full", full, same(full));
        case(
            "reference",
            "publisher-upper-case",
            "Platform.Engineering/formae",
            same(full),
        );
        case("reference", "empty", "", bad("invalid-name"));
        case("reference", "empty-publisher", "/x", bad("invalid-domain"));
        case(
            "reference",
            "short-upper-case",
            "Formae",
            bad("invalid-name"),
        );
        case(
            "reference",
            "with-version",
            "formae@1.2.3",
            bad("invalid-name"),
        );

        let id = format!("{full}@1.2.3_{T1}");
        case("id", "plain", &id, same(&id));
        case(
            "id",
            "pre-release",
            &format!("{full}@1.2.3-rc.1_{T1}"),
            same(&format!("{full}@1.2.3-rc.1_{T1}")),
        );
        case(
            "id",
            "no-build-time",
            &format!("{full}@1.2.3"),
            bad("invalid-name"),
        );
        case(
            "id",
            "no-publisher",
            &format!("formae@1.2.3_{T1}"),
            bad("invalid-name"),
        );
        case("id", "no-version", full, bad("invalid-name"));
        case(
            "id",
            "empty-version",
            &format!("{full}@"),
            bad("invalid-version"),
        );
        case(
            "id",
            "bad-version",
            &format!("{full}@1.2_{T1}"),
            bad("invalid-version"),
        );
        case(
            "id",
            "two-at-signs",
            &format!("{full}@1.2.3_{T1}@x"),
            bad("invalid-version"),
        );
        out
    }

    vector_tests!("testdata/vectors/names.json", Layout::Lines);
}

mod versions {
    use super::*;
    use orbital::Version;

    /// Reading `text` as a version.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Case {
        name: String,
        text: String,
        expect: Parsed,
    }

    impl Case {
        fn run(&self) -> Parsed {
            Parsed::of(self.text.parse::<Version>())
        }
    }

    fn cases() -> Vec<Case> {
        let mut out = Vec::new();
        let mut case = |name: &str, text: &str, ok: bool| {
            out.push(Case {
                name: name.to_string(),
                text: text.to_string(),
                expect: if ok {
                    Parsed::ok(text)
                } else {
                    Parsed::err("invalid-version")
                },
            });
        };

        case("zero", "0.0.0", true);
        case("plain", "1.2.3", true);
        case("several-digits", "10.20.30", true);
        case("largest-number", "18446744073709551615.0.0", true);
        case("pre-release", "1.2.3-rc.1", true);
        case("pre-release-zero", "1.2.3-0", true);
        case("pre-release-hyphens", "1.2.3-alpha-1.x-y", true);
        case("pre-release-is-a-hyphen", "1.2.3--", true);
        case("pre-release-letters-with-leading-zero", "1.2.3-0a", true);
        case("pre-release-upper-case", "1.2.3-RC.1", true);
        // semantic versioning's build metadata is not accepted
        case("metadata", "1.2.3+build.42", false);
        case("metadata-digits", "1.2.3+001", false);
        case("metadata-after-a-pre-release", "1.2.3-rc.1+b", false);
        case(
            "metadata-before-a-build-time",
            &format!("1.2.3+b_{T1}"),
            false,
        );
        case("build-time", &format!("1.2.3_{T1}"), true);
        case("everything", "1.2.3-rc.1.x_20000229T235959Z", true);
        case("build-time-year-zero", "1.2.3_00000101T000000Z", true);
        case("build-time-last-second", "1.2.3_99991231T235959Z", true);

        case("empty", "", false);
        case("one-number", "1", false);
        case("two-numbers", "1.2", false);
        case("four-numbers", "1.2.3.4", false);
        case("empty-number", "1..3", false);
        case("major-leading-zero", "01.2.3", false);
        case("minor-leading-zero", "1.02.3", false);
        case("patch-leading-zero", "1.2.03", false);
        case("number-too-large", "18446744073709551616.0.0", false);
        case("v-prefix", "v1.2.3", false);
        case("negative", "-1.2.3", false);
        case("negative-minor", "1.-2.3", false);
        case("letters", "1.x.3", false);
        case("non-ascii-digits", "١.2.3", false);
        case("empty-pre-release", "1.2.3-", false);
        case("empty-metadata", "1.2.3+", false);
        case("pre-release-leading-zero", "1.2.3-01", false);
        case("pre-release-empty-identifier", "1.2.3-rc..1", false);
        case("pre-release-trailing-dot", "1.2.3-rc.", false);
        case("pre-release-non-ascii", "1.2.3-é", false);
        case("plus-sign-in-a-pre-release", "1.2.3-rc+1", false);
        case("leading-space", " 1.2.3", false);
        case("trailing-space", "1.2.3 ", false);
        case("empty-build-time", "1.2.3_", false);
        case("build-time-date-only", "1.2.3_20261221", false);
        case("build-time-lower-case", "1.2.3_20261221t093000z", false);
        case("build-time-no-z", "1.2.3_20261221T093000", false);
        case(
            "build-time-with-separators",
            "1.2.3_2026-12-21T09:30:00Z",
            false,
        );
        case("build-time-month-zero", "1.2.3_20260021T093000Z", false);
        case("build-time-month-13", "1.2.3_20261321T093000Z", false);
        case("build-time-day-zero", "1.2.3_20261200T093000Z", false);
        case("build-time-february-30", "1.2.3_20260230T093000Z", false);
        case(
            "build-time-not-a-leap-year",
            "1.2.3_20250229T093000Z",
            false,
        );
        case(
            "build-time-century-not-leap",
            "1.2.3_21000229T093000Z",
            false,
        );
        case("build-time-hour-24", "1.2.3_20261221T240000Z", false);
        case("build-time-minute-60", "1.2.3_20261221T096000Z", false);
        case("build-time-second-60", "1.2.3_20261221T093060Z", false);
        case("build-time-letters", "1.2.3_2026122aT093000Z", false);
        case("two-build-times", &format!("1.2.3_{T1}_{T1}"), false);
        case("underscore-in-pre-release", "1.2.3-rc_1", false);
        case("only-a-build-time", &format!("_{T1}"), false);
        out.push(Case {
            name: "build-time-century-leap".to_string(),
            text: "1.2.3_20000229T000000Z".to_string(),
            expect: Parsed::ok("1.2.3_20000229T000000Z"),
        });
        out
    }

    vector_tests!("testdata/vectors/versions.json", Layout::Lines);
}

mod version_order {
    use super::*;
    use orbital::Version;
    use std::cmp::Ordering;

    /// How version `a` stands to version `b`.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Case {
        name: String,
        a: String,
        b: String,
        expect: Expect,
    }

    /// Each of `release` and `order` is `<`, `=` or `>`.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Expect {
        /// By release alone.
        release: String,
        /// In the order of versions.
        order: String,
        same_build: bool,
    }

    fn sign(order: Ordering) -> String {
        match order {
            Ordering::Less => "<",
            Ordering::Equal => "=",
            Ordering::Greater => ">",
        }
        .to_string()
    }

    impl Case {
        fn run(&self) -> Expect {
            let a: Version = self.a.parse().unwrap();
            let b: Version = self.b.parse().unwrap();
            // the order is the same seen from the other side
            assert_eq!(a.cmp(&b), b.cmp(&a).reverse(), "{}", self.name);
            assert_eq!(
                a.cmp_release(&b),
                b.cmp_release(&a).reverse(),
                "{}",
                self.name
            );
            assert_eq!(a.same_build(&b), b.same_build(&a), "{}", self.name);
            assert_eq!(a == b, a.cmp(&b) == Ordering::Equal, "{}", self.name);
            Expect {
                release: sign(a.cmp_release(&b)),
                order: sign(a.cmp(&b)),
                same_build: a.same_build(&b),
            }
        }
    }

    fn cases() -> Vec<Case> {
        let mut out = Vec::new();
        let mut case = |name: &str, a: &str, b: &str, release: &str, order: &str, same: bool| {
            out.push(Case {
                name: name.to_string(),
                a: a.to_string(),
                b: b.to_string(),
                expect: Expect {
                    release: release.to_string(),
                    order: order.to_string(),
                    same_build: same,
                },
            });
        };
        let at = |version: &str, time: &str| format!("{version}_{time}");

        case("patch", "1.2.3", "1.2.4", "<", "<", false);
        case("minor-as-numbers", "1.2.3", "1.10.0", "<", "<", false);
        case("major-first", "2.0.0", "1.99.99", ">", ">", false);
        case(
            "large-numbers",
            "1.0.9999999999",
            "1.0.10000000000",
            "<",
            "<",
            false,
        );
        case(
            "pre-release-before-release",
            "1.2.3-rc.1",
            "1.2.3",
            "<",
            "<",
            false,
        );
        case(
            "pre-release-as-text",
            "1.2.3-alpha",
            "1.2.3-beta",
            "<",
            "<",
            false,
        );
        case(
            "pre-release-as-numbers",
            "1.2.3-rc.2",
            "1.2.3-rc.10",
            "<",
            "<",
            false,
        );
        case(
            "pre-release-number-before-text",
            "1.2.3-1",
            "1.2.3-alpha",
            "<",
            "<",
            false,
        );
        case(
            "pre-release-number-before-text-2",
            "1.2.3-999",
            "1.2.3-0a",
            "<",
            "<",
            false,
        );
        case(
            "pre-release-fewer-first",
            "1.2.3-alpha",
            "1.2.3-alpha.1",
            "<",
            "<",
            false,
        );
        case(
            "pre-release-second-identifier",
            "1.2.3-alpha.1",
            "1.2.3-alpha.beta",
            "<",
            "<",
            false,
        );
        case(
            "pre-release-upper-before-lower",
            "1.2.3-Beta",
            "1.2.3-alpha",
            "<",
            "<",
            false,
        );
        case(
            "pre-release-hyphen-before-digit",
            "1.2.3-a-",
            "1.2.3-a0",
            "<",
            "<",
            false,
        );
        case(
            "pre-release-numbers-beyond-64-bits",
            "1.2.3-99999999999999999999",
            "1.2.3-100000000000000000000",
            "<",
            "<",
            false,
        );
        case(
            "pre-release-equal",
            "1.2.3-rc.1",
            "1.2.3-rc.1",
            "=",
            "=",
            false,
        );
        case("same-release", "1.2.3", "1.2.3", "=", "=", false);
        case(
            "build-time",
            &at("1.2.3", T1),
            &at("1.2.3", T2),
            "=",
            "<",
            false,
        );
        case(
            "build-time-years",
            &at("1.2.3", T2),
            &at("1.2.3", T3),
            "=",
            "<",
            false,
        );
        case(
            "no-build-time-first",
            "1.2.3",
            &at("1.2.3", T1),
            "=",
            "<",
            false,
        );
        case(
            "same-build",
            &at("1.2.3", T1),
            &at("1.2.3", T1),
            "=",
            "=",
            true,
        );
        case(
            "release-before-build-time",
            &at("1.2.4", T1),
            &at("1.2.3", T3),
            ">",
            ">",
            false,
        );
        case(
            "pre-release-before-build-time",
            &at("1.2.3-rc.1", T3),
            &at("1.2.3", T1),
            "<",
            "<",
            false,
        );
        case(
            "same-time-other-release",
            &at("1.2.3", T1),
            &at("1.2.4", T1),
            "<",
            "<",
            false,
        );
        out
    }

    vector_tests!("testdata/vectors/version_order.json", Layout::Lines);
}

mod build_times {
    use super::*;
    use orbital::BuildTime;

    /// The build time for a count of seconds since 1970-01-01T00:00:00Z.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Case {
        name: String,
        seconds: i64,
        /// `ok` and the build time, or `out-of-range`.
        expect: Parsed,
    }

    impl Case {
        fn run(&self) -> Parsed {
            match BuildTime::from_unix_seconds(self.seconds) {
                Some(time) => {
                    // what is written reads back as the same time
                    assert_eq!(time.to_string().parse::<BuildTime>().unwrap(), time);
                    Parsed::ok(time.to_string())
                }
                None => Parsed::err("out-of-range"),
            }
        }
    }

    fn cases() -> Vec<Case> {
        let case = |name: &str, seconds: i64, text: Option<&str>| Case {
            name: name.to_string(),
            seconds,
            expect: match text {
                Some(text) => Parsed::ok(text),
                None => Parsed::err("out-of-range"),
            },
        };
        vec![
            case("epoch", 0, Some("19700101T000000Z")),
            case("second-before-epoch", -1, Some("19691231T235959Z")),
            case("end-of-first-day", 86_399, Some("19700101T235959Z")),
            case("second-day", 86_400, Some("19700102T000000Z")),
            case("leap-day-2000", 951_782_400, Some("20000229T000000Z")),
            case("day-after-leap-day", 951_868_800, Some("20000301T000000Z")),
            case(
                "not-a-leap-year-1900",
                -2_203_891_200,
                Some("19000301T000000Z"),
            ),
            case(
                "end-of-february-1900",
                -2_203_891_201,
                Some("19000228T235959Z"),
            ),
            case("leap-day-2024", 1_709_164_800, Some("20240229T000000Z")),
            case("end-of-2026", 1_798_761_599, Some("20261231T235959Z")),
            case("start-of-2027", 1_798_761_600, Some("20270101T000000Z")),
            case("a-build", 1_797_845_400, Some(T1)),
            case("beyond-32-bits", 4_102_444_800, Some("21000101T000000Z")),
            case("last-second", 253_402_300_799, Some("99991231T235959Z")),
            case("year-10000", 253_402_300_800, None),
            case("first-second", -62_167_219_200, Some("00000101T000000Z")),
            case("before-year-zero", -62_167_219_201, None),
            case("largest", i64::MAX, None),
            case("smallest", i64::MIN, None),
        ]
    }

    vector_tests!("testdata/vectors/build_times.json", Layout::Lines);
}

mod platforms {
    use super::*;
    use orbital::{Arch, Os, Platform};

    /// For `os`, `arch` and `platform`: reading `text`. For `runs`: whether a
    /// package for the platform `text` runs on `host`, as `yes` or `no`. For
    /// `accepts`: the platforms the host `text` accepts, joined by spaces.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Case {
        name: String,
        kind: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
        expect: Parsed,
    }

    impl Case {
        fn run(&self) -> Parsed {
            match self.kind.as_str() {
                "os" => Parsed::of(self.text.parse::<Os>()),
                "arch" => Parsed::of(self.text.parse::<Arch>()),
                "platform" => Parsed::of(self.text.parse::<Platform>()),
                "runs" => {
                    let read = || -> orbital::Result<Parsed> {
                        let package: Platform = self.text.parse()?;
                        let host: Platform = self.host.as_ref().unwrap().parse()?;
                        assert!(host.is_host(), "{}", self.name);
                        // what a host accepts is exactly what runs on it
                        assert_eq!(
                            host.accepts().contains(&package),
                            package.runs_on(host),
                            "{}",
                            self.name
                        );
                        Ok(Parsed::ok(if package.runs_on(host) { "yes" } else { "no" }))
                    };
                    read().unwrap_or_else(|error| Parsed::err(pelz::Code::code(&error)))
                }
                "accepts" => match self.text.parse::<Platform>() {
                    Ok(host) => {
                        let accepted: Vec<String> =
                            host.accepts().iter().map(Platform::to_string).collect();
                        Parsed::ok(accepted.join(" "))
                    }
                    Err(error) => Parsed::err(pelz::Code::code(&error)),
                },
                other => panic!("unknown kind {other}"),
            }
        }
    }

    fn cases() -> Vec<Case> {
        let mut out = Vec::new();
        let mut case = |kind: &str, name: &str, text: &str, host: Option<&str>, expect: Parsed| {
            out.push(Case {
                name: format!("{kind}-{name}"),
                kind: kind.to_string(),
                text: text.to_string(),
                host: host.map(str::to_string),
                expect,
            });
        };
        let bad = || Parsed::err("invalid-platform");

        for os in ["linux", "darwin", "all"] {
            case("os", os, os, None, Parsed::ok(os));
        }
        case("os", "upper-case", "Linux", None, bad());
        case("os", "macos", "macos", None, bad());
        case("os", "windows", "windows", None, bad());
        case("os", "empty", "", None, bad());

        for arch in ["x8664", "arm64", "all"] {
            case("arch", arch, arch, None, Parsed::ok(arch));
        }
        case("arch", "amd64", "amd64", None, bad());
        case("arch", "x86_64", "x86_64", None, bad());
        case("arch", "aarch64", "aarch64", None, bad());
        case("arch", "empty", "", None, bad());

        for os in ["linux", "darwin", "all"] {
            for arch in ["x8664", "arm64", "all"] {
                let platform = format!("{os}-{arch}");
                // Six of the nine pairs. There are no packages for Intel
                // Macs, and nothing is for one architecture and every
                // operating system.
                let expect = match platform.as_str() {
                    "darwin-x8664" | "all-x8664" | "all-arm64" => bad(),
                    _ => Parsed::ok(&platform),
                };
                case("platform", &platform, &platform, None, expect);
            }
        }
        case("platform", "no-arch", "linux", None, bad());
        case("platform", "empty-arch", "linux-", None, bad());
        case("platform", "empty-os", "-arm64", None, bad());
        case("platform", "swapped", "arm64-linux", None, bad());
        case("platform", "three-parts", "linux-arm64-x", None, bad());
        case("platform", "underscore", "linux_arm64", None, bad());
        case("platform", "empty", "", None, bad());

        let yes = || Parsed::ok("yes");
        let no = || Parsed::ok("no");
        let host = Some("linux-arm64");
        case("runs", "same", "linux-arm64", host, yes());
        case("runs", "any-arch", "linux-all", host, yes());
        case("runs", "anything", "all-all", host, yes());
        case("runs", "other-arch", "linux-x8664", host, no());
        case("runs", "other-os", "darwin-arm64", host, no());
        case("runs", "other-os-any-arch", "darwin-all", host, no());
        case("runs", "any-os-one-arch", "all-arm64", host, bad());
        case("runs", "any-os-other-arch", "all-x8664", host, bad());
        case(
            "runs",
            "other-both",
            "darwin-arm64",
            Some("linux-x8664"),
            no(),
        );
        // a pair that is no platform is neither a package's nor a host's
        case("runs", "no-such-platform", "darwin-x8664", host, bad());
        case(
            "runs",
            "no-such-host",
            "darwin-all",
            Some("darwin-x8664"),
            bad(),
        );

        case(
            "accepts",
            "linux-arm64",
            "linux-arm64",
            None,
            Parsed::ok("linux-arm64 linux-all all-all"),
        );
        case(
            "accepts",
            "darwin-arm64",
            "darwin-arm64",
            None,
            Parsed::ok("darwin-arm64 darwin-all all-all"),
        );
        // each once, for a platform that is not a machine's
        case(
            "accepts",
            "every-architecture",
            "linux-all",
            None,
            Parsed::ok("linux-all all-all"),
        );
        case(
            "accepts",
            "everything",
            "all-all",
            None,
            Parsed::ok("all-all"),
        );
        case("accepts", "no-such-host", "darwin-x8664", None, bad());
        out
    }

    vector_tests!("testdata/vectors/platforms.json", Layout::Lines);
}

mod requirements {
    use super::*;
    use orbital::{Requirement, Version};

    /// Whether `version` meets the requirement written as `requirement`.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Case {
        name: String,
        /// The requirement, as JSON text.
        requirement: String,
        version: String,
        /// `met`, `unmet`, or the code of the error reading the requirement fails with.
        expect: String,
    }

    impl Case {
        fn run(&self) -> String {
            let version: Version = self.version.parse().unwrap();
            match Requirement::from_json(self.requirement.as_bytes()) {
                Ok(requirement) => {
                    // what is written reads back as the same requirement
                    let written = requirement.to_json().unwrap();
                    assert_eq!(
                        Requirement::from_json(written.as_bytes()).unwrap(),
                        requirement,
                        "{}",
                        self.name
                    );
                    if requirement.is_met_by(&version) {
                        "met".to_string()
                    } else {
                        "unmet".to_string()
                    }
                }
                Err(err) => pelz::Code::code(&err).to_string(),
            }
        }
    }

    fn cases() -> Vec<Case> {
        let mut out = Vec::new();
        let mut json = |name: &str, requirement: String, version: &str, expect: &str| {
            out.push(Case {
                name: name.to_string(),
                requirement,
                version: version.to_string(),
                expect: expect.to_string(),
            });
        };
        let pkg = "platform.engineering/formae";
        let with = |operator: &str, version: &str| {
            format!(
                r#"{{"name":"{pkg}","method":"depends","operator":"{operator}","version":"{version}"}}"#
            )
        };
        let at = |version: &str, time: &str| format!("{version}_{time}");

        let any = format!(r#"{{"name":"{pkg}","method":"depends","operator":"ANY"}}"#);
        json("any", any.clone(), &at("0.0.1", T1), "met");
        json("any-release", any, "9.9.9", "met");

        // a requirement that names a release stands for all of its builds
        json(
            "eq-release-a-build",
            with("EQ", "1.2.3"),
            &at("1.2.3", T1),
            "met",
        );
        json(
            "eq-release-another-build",
            with("EQ", "1.2.3"),
            &at("1.2.3", T3),
            "met",
        );
        json(
            "eq-release-the-release",
            with("EQ", "1.2.3"),
            "1.2.3",
            "met",
        );
        json(
            "eq-release-later",
            with("EQ", "1.2.3"),
            &at("1.2.4", T1),
            "unmet",
        );
        json(
            "eq-release-earlier",
            with("EQ", "1.2.3"),
            &at("1.2.2", T1),
            "unmet",
        );
        json(
            "eq-release-pre-release",
            with("EQ", "1.2.3"),
            &at("1.2.3-rc.1", T1),
            "unmet",
        );
        json(
            "eq-pre-release",
            with("EQ", "1.2.3-rc.1"),
            &at("1.2.3-rc.1", T1),
            "met",
        );

        // one that names a build means that build
        json(
            "eq-build-same",
            with("EQ", &at("1.2.3", T2)),
            &at("1.2.3", T2),
            "met",
        );
        json(
            "eq-build-earlier",
            with("EQ", &at("1.2.3", T2)),
            &at("1.2.3", T1),
            "unmet",
        );
        json(
            "eq-build-later",
            with("EQ", &at("1.2.3", T2)),
            &at("1.2.3", T3),
            "unmet",
        );
        json(
            "eq-build-no-build-time",
            with("EQ", &at("1.2.3", T2)),
            "1.2.3",
            "unmet",
        );

        json(
            "exq-same",
            with("EXQ", &at("1.2.3", T2)),
            &at("1.2.3", T2),
            "met",
        );
        json(
            "exq-other-time",
            with("EXQ", &at("1.2.3", T2)),
            &at("1.2.3", T3),
            "unmet",
        );
        json(
            "exq-other-release",
            with("EXQ", &at("1.2.3", T2)),
            &at("1.2.4", T2),
            "unmet",
        );
        json(
            "exq-no-build-time",
            with("EXQ", &at("1.2.3", T2)),
            "1.2.3",
            "unmet",
        );
        json(
            "exq-needs-a-build-time",
            with("EXQ", "1.2.3"),
            &at("1.2.3", T1),
            "invalid-requirement",
        );

        json(
            "gte-release-same",
            with("GTE", "1.2.3"),
            &at("1.2.3", T1),
            "met",
        );
        json(
            "gte-release-later",
            with("GTE", "1.2.3"),
            &at("1.3.0", T1),
            "met",
        );
        json(
            "gte-release-earlier",
            with("GTE", "1.2.3"),
            &at("1.2.2", T3),
            "unmet",
        );
        json(
            "gte-release-pre-release",
            with("GTE", "1.2.3"),
            &at("1.2.3-rc.1", T3),
            "unmet",
        );
        json(
            "gte-release-no-build-time",
            with("GTE", "1.2.3"),
            "1.2.3",
            "met",
        );
        json(
            "gte-build-same",
            with("GTE", &at("1.2.3", T2)),
            &at("1.2.3", T2),
            "met",
        );
        json(
            "gte-build-later",
            with("GTE", &at("1.2.3", T2)),
            &at("1.2.3", T3),
            "met",
        );
        json(
            "gte-build-earlier",
            with("GTE", &at("1.2.3", T2)),
            &at("1.2.3", T1),
            "unmet",
        );
        json(
            "gte-build-later-release",
            with("GTE", &at("1.2.3", T2)),
            &at("1.2.4", T1),
            "met",
        );
        json(
            "gte-build-earlier-release",
            with("GTE", &at("1.2.3", T2)),
            &at("1.2.2", T3),
            "unmet",
        );
        json(
            "gte-build-no-build-time",
            with("GTE", &at("1.2.3", T2)),
            "1.2.3",
            "unmet",
        );

        json(
            "lte-release-same",
            with("LTE", "1.2.3"),
            &at("1.2.3", T3),
            "met",
        );
        json(
            "lte-release-earlier",
            with("LTE", "1.2.3"),
            &at("1.2.2", T3),
            "met",
        );
        json(
            "lte-release-later",
            with("LTE", "1.2.3"),
            &at("1.2.4", T1),
            "unmet",
        );
        json(
            "lte-release-pre-release",
            with("LTE", "1.2.3"),
            &at("1.2.3-rc.1", T3),
            "met",
        );
        json(
            "lte-build-same",
            with("LTE", &at("1.2.3", T2)),
            &at("1.2.3", T2),
            "met",
        );
        json(
            "lte-build-earlier",
            with("LTE", &at("1.2.3", T2)),
            &at("1.2.3", T1),
            "met",
        );
        json(
            "lte-build-later",
            with("LTE", &at("1.2.3", T2)),
            &at("1.2.3", T3),
            "unmet",
        );
        json(
            "lte-build-earlier-release",
            with("LTE", &at("1.2.3", T2)),
            &at("1.2.2", T3),
            "met",
        );
        json(
            "lte-build-later-release",
            with("LTE", &at("1.2.3", T2)),
            &at("1.2.4", T1),
            "unmet",
        );
        json(
            "lte-build-no-build-time",
            with("LTE", &at("1.2.3", T2)),
            "1.2.3",
            "met",
        );

        let v = &at("1.2.3", T1);
        json(
            "any-with-a-version",
            with("ANY", "1.2.3"),
            v,
            "invalid-requirement",
        );
        for operator in ["EQ", "EXQ", "GTE", "LTE"] {
            json(
                &format!("{}-without-a-version", operator.to_lowercase()),
                format!(r#"{{"name":"{pkg}","method":"depends","operator":"{operator}"}}"#),
                v,
                "invalid-requirement",
            );
        }
        json(
            "unknown-method",
            format!(r#"{{"name":"{pkg}","method":"suggests","operator":"ANY"}}"#),
            v,
            "invalid-requirement",
        );
        json(
            "unknown-operator",
            with("GT", "1.2.3"),
            v,
            "invalid-requirement",
        );
        json(
            "operator-lower-case",
            with("gte", "1.2.3"),
            v,
            "invalid-requirement",
        );
        json(
            "short-name",
            r#"{"name":"formae","method":"depends","operator":"ANY"}"#.to_string(),
            v,
            "invalid-name",
        );
        json("bad-version", with("EQ", "1.2"), v, "invalid-version");
        json(
            "null-version",
            format!(r#"{{"name":"{pkg}","method":"depends","operator":"ANY","version":null}}"#),
            v,
            "invalid-json",
        );
        json(
            "unknown-field",
            format!(r#"{{"name":"{pkg}","method":"depends","operator":"ANY","optional":true}}"#),
            v,
            "invalid-json",
        );
        json(
            "missing-method",
            format!(r#"{{"name":"{pkg}","operator":"ANY"}}"#),
            v,
            "invalid-json",
        );
        json("not-an-object", format!(r#""{pkg}""#), v, "invalid-json");
        json(
            "conflicts",
            format!(
                r#"{{"name":"{pkg}","method":"conflicts","operator":"LTE","version":"1.2.3"}}"#
            ),
            v,
            "met",
        );
        // provides: a name, or one release of it
        let provides = |rest: &str| format!(r#"{{"name":"{pkg}","method":"provides"{rest}}}"#);
        json("provides-any", provides(r#","operator":"ANY""#), v, "met");
        json(
            "provides-a-release",
            provides(r#","operator":"EQ","version":"2.0.0""#),
            v,
            "unmet",
        );
        json(
            "provides-a-pre-release",
            provides(r#","operator":"EQ","version":"1.2.3-rc.1""#),
            &at("1.2.3-rc.1", T1),
            "met",
        );
        json(
            "provides-a-build",
            provides(&format!(r#","operator":"EQ","version":"1.2.3_{T1}""#)),
            v,
            "invalid-requirement",
        );
        for operator in ["GTE", "LTE"] {
            json(
                &format!("provides-{}", operator.to_lowercase()),
                provides(&format!(r#","operator":"{operator}","version":"1.2.3""#)),
                v,
                "invalid-requirement",
            );
        }
        json(
            "provides-exq",
            provides(&format!(r#","operator":"EXQ","version":"1.2.3_{T1}""#)),
            v,
            "invalid-requirement",
        );
        json(
            "provides-eq-without-a-version",
            provides(r#","operator":"EQ""#),
            v,
            "invalid-requirement",
        );
        out
    }

    vector_tests!("testdata/vectors/requirements.json", Layout::Lines);
}

mod requests {
    use super::*;
    use orbital::Request;

    /// Reading `text` as what a person asks for.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Case {
        name: String,
        text: String,
        expect: Expect,
    }

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Expect {
        /// `ok` or an error code.
        result: String,
        /// For `ok`: the request written back.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// For `ok`: the publisher, if the request names one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        publisher: Option<String>,
        /// For `ok`: the operator the request means.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        operator: Option<String>,
    }

    impl Case {
        fn run(&self) -> Expect {
            match self.text.parse::<Request>() {
                Ok(request) => Expect {
                    result: "ok".to_string(),
                    text: Some(request.to_string()),
                    publisher: request
                        .reference
                        .publisher
                        .as_ref()
                        .map(ToString::to_string),
                    operator: Some(request.operator().to_string()),
                },
                Err(err) => Expect {
                    result: pelz::Code::code(&err).to_string(),
                    text: None,
                    publisher: None,
                    operator: None,
                },
            }
        }
    }

    fn cases() -> Vec<Case> {
        let ok =
            |name: &str, text: &str, written: &str, publisher: Option<&str>, operator: &str| Case {
                name: name.to_string(),
                text: text.to_string(),
                expect: Expect {
                    result: "ok".to_string(),
                    text: Some(written.to_string()),
                    publisher: publisher.map(str::to_string),
                    operator: Some(operator.to_string()),
                },
            };
        let bad = |name: &str, text: &str, code: &str| Case {
            name: name.to_string(),
            text: text.to_string(),
            expect: Expect {
                result: code.to_string(),
                text: None,
                publisher: None,
                operator: None,
            },
        };
        let publisher = Some("platform.engineering");
        let build = format!("formae@1.2.3_{T1}");
        let full_build = format!("platform.engineering/formae@1.2.3_{T1}");
        vec![
            ok("short", "formae", "formae", None, "ANY"),
            ok("short-release", "formae@1.2.3", "formae@1.2.3", None, "EQ"),
            ok("short-build", &build, &build, None, "EXQ"),
            ok(
                "full",
                "platform.engineering/formae",
                "platform.engineering/formae",
                publisher,
                "ANY",
            ),
            ok(
                "full-release",
                "platform.engineering/formae@1.2.3-rc.1",
                "platform.engineering/formae@1.2.3-rc.1",
                publisher,
                "EQ",
            ),
            ok("full-build", &full_build, &full_build, publisher, "EXQ"),
            ok(
                "publisher-upper-case",
                "Platform.Engineering/formae@1.2.3",
                "platform.engineering/formae@1.2.3",
                publisher,
                "EQ",
            ),
            bad("empty", "", "invalid-name"),
            bad("only-a-version", "@1.2.3", "invalid-name"),
            bad("empty-version", "formae@", "invalid-version"),
            bad("bad-version", "formae@latest", "invalid-version"),
            bad("two-at-signs", "formae@1.2.3@4", "invalid-version"),
            bad("upper-case", "Formae", "invalid-name"),
            bad("empty-publisher", "/formae", "invalid-domain"),
            bad("operator-in-text", "formae>=1.2.3", "invalid-name"),
        ]
    }

    vector_tests!("testdata/vectors/requests.json", Layout::Lines);
}

mod fields {
    use super::*;
    use orbital::{Mode, Owner, Target, TreePath};

    /// Reading `text` as a `path`, a symlink `target`, an `owner` or a `mode`.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Case {
        name: String,
        kind: String,
        text: String,
        expect: Parsed,
    }

    impl Case {
        fn run(&self) -> Parsed {
            match self.kind.as_str() {
                "path" => Parsed::of(self.text.parse::<TreePath>()),
                "target" => Parsed::of(self.text.parse::<Target>()),
                "owner" => Parsed::of(self.text.parse::<Owner>()),
                "mode" => Parsed::of(self.text.parse::<Mode>()),
                other => panic!("unknown kind {other}"),
            }
        }
    }

    fn cases() -> Vec<Case> {
        let mut out = Vec::new();
        let mut case = |kind: &str, name: &str, text: &str, code: Option<&str>| {
            out.push(Case {
                name: format!("{kind}-{name}"),
                kind: kind.to_string(),
                text: text.to_string(),
                expect: match code {
                    None => Parsed::ok(text),
                    Some(code) => Parsed::err(code),
                },
            });
        };
        let path = Some("invalid-path");

        case("path", "file", "ops", None);
        case("path", "nested", "bin/ops", None);
        case("path", "deep", "share/doc/formae/README.md", None);
        case("path", "dots-in-names", "lib/.hidden/a..b/...", None);
        case("path", "spaces", "share/My App/a b", None);
        case("path", "non-ascii", "share/café/ファイル", None);
        case("path", "backslash-is-a-character", "a\\b", None);
        case("path", "tilde", "~/x", None);
        case("path", "longest", &"a".repeat(4096), None);
        case("path", "too-long", &"a".repeat(4097), path);
        case("path", "empty", "", path);
        case("path", "absolute", "/bin/ops", path);
        case("path", "root", "/", path);
        case("path", "trailing-slash", "bin/", path);
        case("path", "doubled-slash", "bin//ops", path);
        case("path", "dot", ".", path);
        case("path", "dot-component", "bin/./ops", path);
        case("path", "leading-dot-component", "./bin", path);
        case("path", "dot-dot", "..", path);
        case("path", "leading-dot-dot", "../etc/passwd", path);
        case("path", "inner-dot-dot", "bin/../../etc", path);
        case("path", "trailing-dot-dot", "bin/..", path);
        case("path", "nul", "bin/o\0ps", path);
        case("path", "newline", "bin/o\nps", path);
        case("path", "tab", "bin/o\tps", path);
        case("path", "escape-character", "bin/\u{1b}[2Jops", path);
        case("path", "delete", "bin/o\u{7f}ps", path);
        case("path", "c1-control", "bin/o\u{9b}ps", path);
        case(
            "path",
            "line-separator-is-a-character",
            "bin/o\u{2028}ps",
            None,
        );

        case("target", "relative", "ops", None);
        case("target", "up", "../lib/libx.so.1", None);
        case("target", "absolute", "/usr/bin/env", None);
        case("target", "odd", "a//b/./c/", None);
        case("target", "longest", &"a".repeat(4096), None);
        case("target", "too-long", &"a".repeat(4097), path);
        case("target", "empty", "", path);
        case("target", "nul", "a\0b", path);
        case("target", "newline", "a\nb", path);
        case("target", "escape-character", "a\u{1b}b", path);
        case("target", "c1-control", "a\u{85}b", path);

        let owner = Some("invalid-owner");
        case("owner", "root", "root", None);
        case("owner", "with-signs", "_www-data.1", None);
        case("owner", "upper-case", "Admin", None);
        case("owner", "number", "0", None);
        case("owner", "non-ascii", "josé", None);
        case("owner", "longest", &"a".repeat(255), None);
        case("owner", "too-long", &"a".repeat(256), owner);
        case("owner", "empty", "", owner);
        case("owner", "colon", "root:wheel", owner);
        case("owner", "slash", "a/b", owner);
        case("owner", "nul", "a\0b", owner);
        case("owner", "newline", "a\nb", owner);
        case("owner", "escape-character", "a\u{1b}b", owner);
        case("owner", "c1-control", "a\u{9f}b", owner);
        case("owner", "space", "domain users", None);

        let mode = Some("invalid-mode");
        case("mode", "directory", "0755", None);
        case("mode", "file", "0644", None);
        case("mode", "none", "0000", None);
        case("mode", "all", "7777", None);
        case("mode", "set-user-id", "4755", None);
        case("mode", "sticky", "1777", None);
        case("mode", "three-digits", "755", mode);
        case("mode", "five-digits", "00755", mode);
        case("mode", "not-octal", "0788", mode);
        case("mode", "octal-prefix", "0o755", mode);
        case("mode", "letters", "rwxr", mode);
        case("mode", "empty", "", mode);
        case("mode", "non-ascii-digits", "٠٧٥٥", mode);
        out
    }

    vector_tests!("testdata/vectors/fields.json", Layout::Lines);
}

#[test]
fn a_version_is_made_and_read_in_parts() {
    use orbital::{BuildTime, Version};
    let release = Version::new(1, 2, 3).with_pre_release("rc.1").unwrap();
    assert_eq!(release.to_string(), "1.2.3-rc.1");
    assert!(!release.is_build());
    assert!(Version::new(1, 2, 3).with_pre_release("rc..1").is_err());
    assert!(Version::new(1, 2, 3).with_pre_release("01").is_err());
    // what is said of one that is refused is what was asked for
    let refused = release.clone().with_pre_release("01").unwrap_err();
    assert!(refused.to_string().contains("1.2.3-01"), "{refused}");
    assert!(!refused.to_string().contains("rc.1"), "{refused}");
    assert_eq!(
        release.clone().with_pre_release("").unwrap(),
        Version::new(1, 2, 3)
    );

    let built = BuildTime::new(2026, 12, 21, 9, 30, 0).unwrap();
    let build = release.clone().at(built);
    assert!(build.is_build());
    assert_eq!(build.release(), release);

    // a build time is read in parts, and is the same time as a count of
    // seconds and as a date and time
    assert_eq!(
        (
            built.year(),
            built.month(),
            built.day(),
            built.hour(),
            built.minute(),
            built.second()
        ),
        (2026, 12, 21, 9, 30, 0)
    );
    for seconds in [
        0,
        951_782_400,
        1_798_018_200,
        253_402_300_799,
        -62_167_219_200,
    ] {
        let time = BuildTime::from_unix_seconds(seconds).unwrap();
        assert_eq!(time.to_unix_seconds(), seconds, "{time}");
    }
    let at: time::OffsetDateTime = built.into();
    assert_eq!(at.unix_timestamp(), built.to_unix_seconds());
    assert_eq!(BuildTime::try_from(at).unwrap(), built);
}
