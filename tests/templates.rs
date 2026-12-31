//! Templates: what makes one a Pkl module, what it reads, and what it
//! writes when it is evaluated.
//!
//! The cases are the cross-implementation test vectors: they hold what
//! makes a template a module, which evaluates nothing. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(all(feature = "engine", unix))]

mod common;

use orbital::engine::template::{In, Of, compile, render, roots};
use orbital::tree::Setting;
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

fn setting(name: &str, kind: &str, value: &str) -> Setting {
    Setting {
        name: name.to_string(),
        kind: kind.to_string(),
        value: value.to_string(),
    }
}

/// What a template of the tests reads.
fn read() -> String {
    let told = [
        ("app", setting("debug", "Boolean", "false")),
        ("app", setting("hostnames", "other", "[\"app.example.com\",\"www.example.com\"]")),
        ("app", setting("log-level", "String", "info")),
        ("app", setting("port", "Int", "8443")),
        (
            "app",
            setting(
                "upstreams",
                "other",
                "{\"api\":{\"url\":\"http://10.0.0.5:9000\",\"weight\":3},\"static\":{\"url\":\"http://10.0.0.6:9001\",\"weight\":1}}",
            ),
        ),
        ("logging", setting("level", "String", "warn")),
    ]
    .map(|(namespace, setting)| (namespace.to_string(), setting));
    let of = Of {
        name: "app".to_string(),
        publisher: "a.example".to_string(),
        version: "1.4.0".to_string(),
    };
    let within = In {
        root: "/opt/pel".to_string(),
        os: "linux".to_string(),
        arch: "arm64".to_string(),
        properties: vec![setting("channel", "String", "beta")],
    };
    let machine = [
        setting("arch", "String", "arm64"),
        setting("cores", "Int", "8"),
        setting("cores_usable", "Int", "2"),
        setting("cores_limit", "Float", "2.5"),
        setting("fqdn", "String", "web-1.example.com"),
        setting("hostname", "String", "web-1"),
        setting("memory", "Int", "17179869184"),
        setting("memory_usable", "Int", "17179869184"),
        setting("os", "String", "linux"),
        setting("os_version", "String", "6.8.0"),
    ];
    roots(&told, &of, &within, &machine)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// `ok`, or the code of the error.
    result: String,
    /// What is written between what a template reads and the end of the
    /// module: each line of the listing's body, and before it the line of
    /// the template it is from, as `12: text`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    lines: Vec<String>,
    /// For `roots`, the Pkl that says what a template reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// - `compile`: the template `source` made a module, with `ROOTS` as
    ///   what it reads.
    /// - `roots`: what a template reads, from `told`, each `namespace`,
    ///   `name`, `type` and `value`; `properties` and `machine`, each
    ///   `name`, `type` and `value`; a package `a.example/app` at `1.4.0`;
    ///   and a tree at `/opt/pel` for `linux` and `arm64`.
    kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    told: Vec<[String; 4]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    properties: Vec<[String; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    machine: Vec<[String; 3]>,
    expect: Outcome,
}

/// What a template of the `compile` cases reads: one line, so that what
/// follows it in the module is what is looked at.
const ROOTS: &str = "local cfg = new Dynamic {}\n";

impl Case {
    fn run(&self) -> Outcome {
        let refused = |error: orbital::Error| Outcome {
            result: pelz::Code::code(&error).to_string(),
            lines: Vec::new(),
            text: None,
        };
        match self.kind.as_str() {
            "compile" => match compile(&self.source, ROOTS) {
                Err(error) => refused(error),
                Ok(compiled) => {
                    let module: Vec<&str> = compiled.module.lines().collect();
                    assert_eq!(module.len(), compiled.lines.len(), "{}", self.name);
                    // the module is what a template reads, the listing, and
                    // the text it comes to: each as it is known to be
                    assert_eq!(module[0], ROOTS.trim_end(), "{}", self.name);
                    assert_eq!(module[1], "local __parts: Listing<String> = new {");
                    assert_eq!(module[module.len() - 2], "}");
                    assert_eq!(module[module.len() - 1], "text = __parts.join(\"\")");
                    for at in [0, 1, module.len() - 2, module.len() - 1] {
                        assert_eq!(compiled.lines[at], 0, "{}", self.name);
                    }
                    Outcome {
                        result: "ok".to_string(),
                        lines: (2..module.len() - 2)
                            .map(|at| format!("{}: {}", compiled.lines[at], &module[at][2..]))
                            .collect(),
                        text: None,
                    }
                }
            },
            "roots" => {
                let told: Vec<(String, Setting)> = self
                    .told
                    .iter()
                    .map(|[namespace, name, kind, value]| {
                        (namespace.clone(), setting(name, kind, value))
                    })
                    .collect();
                let three = |all: &[[String; 3]]| -> Vec<Setting> {
                    all.iter()
                        .map(|[name, kind, value]| setting(name, kind, value))
                        .collect()
                };
                let of = Of {
                    name: "app".to_string(),
                    publisher: "a.example".to_string(),
                    version: "1.4.0".to_string(),
                };
                let within = In {
                    root: "/opt/pel".to_string(),
                    os: "linux".to_string(),
                    arch: "arm64".to_string(),
                    properties: three(&self.properties),
                };
                Outcome {
                    result: "ok".to_string(),
                    lines: Vec::new(),
                    text: Some(roots(&told, &of, &within, &three(&self.machine))),
                }
            }
            other => panic!("unknown kind {other}"),
        }
    }
}

// --- writing a case ---

fn made(name: &str, source: &str, lines: &[&str]) -> Case {
    Case {
        name: name.to_string(),
        kind: "compile".to_string(),
        source: source.to_string(),
        told: Vec::new(),
        properties: Vec::new(),
        machine: Vec::new(),
        expect: Outcome {
            result: "ok".to_string(),
            lines: lines.iter().map(ToString::to_string).collect(),
            text: None,
        },
    }
}

fn unmade(name: &str, source: &str, code: &str) -> Case {
    Case {
        expect: Outcome {
            result: code.to_string(),
            lines: Vec::new(),
            text: None,
        },
        ..made(name, source, &[])
    }
}

fn cases() -> Vec<Case> {
    vec![
        made("nothing-at-all", "", &[]),
        // text is one string, with what ends its lines written out
        made(
            "text-alone",
            "a \"quoted\" line\n\tand a \\ one\n",
            &["1: \"a \\\"quoted\\\" line\\n\\tand a \\\\ one\\n\""],
        ),
        // an expression is interpolated, on the line it is on
        made(
            "an-expression",
            "port <%= cfg.app.port %>;\nnext\n",
            &[
                "1: \"port \"",
                "1: \"\\(cfg.app.port)\"",
                "1: \";\\nnext\\n\"",
            ],
        ),
        // one that is written over lines is put on one
        made(
            "an-expression-over-lines",
            "a\n<%= cfg.app.hostnames\n      .join(\" \") %>\nb\n",
            &[
                "1: \"a\\n\"",
                "2: \"\\(cfg.app.hostnames .join(\" \"))\"",
                "3: \"\\nb\\n\"",
            ],
        ),
        // A line that holds only tags that write nothing leaves no line:
        // not its blanks, and not its end.
        made(
            "a-line-of-code-leaves-no-line",
            "one\n  <% for (x in xs) { %>\n  - <%= x %>\n  <% } %>\ntwo\n",
            &[
                "1: \"one\\n\"",
                "2: for (x in xs) {",
                "3: \"  - \"",
                "3: \"\\(x)\"",
                "3: \"\\n\"",
                "4: }",
                "5: \"two\\n\"",
            ],
        ),
        // more than one on the line, and a comment among them
        made(
            "a-line-of-tags-that-write-nothing",
            "one\n <%# why %> <% when (c) { %>\t<% } %> \ntwo",
            &["1: \"one\\n\"", "2: when (c) {", "2: }", "3: \"two\""],
        ),
        // the first line and the last are lines as any is
        made(
            "the-first-and-the-last-line",
            "<% local x = 1 %>\nmid\n<%# end %>",
            &["1: local x = 1", "2: \"mid\\n\""],
        ),
        // code beside text is on a line that writes something, and stays
        // where it is: the blanks about it are text
        made(
            "code-beside-text",
            "listen <%= p %><% when (tls) { %> ssl<% } %>;\n  <% when (c) { %> x\n",
            &[
                "1: \"listen \"",
                "1: \"\\(p)\"",
                "1: when (tls) {",
                "1: \" ssl\"",
                "1: }",
                "1: \";\\n  \"",
                "2: when (c) {",
                "2: \" x\\n\"",
            ],
        ),
        // an expression writes, so its line stays as it is
        made(
            "an-expression-alone-on-its-line",
            "a\n  <%= x %>\nb\n",
            &["1: \"a\\n  \"", "2: \"\\(x)\"", "2: \"\\nb\\n\""],
        ),
        // code over lines is put in line for line, each from its own
        made(
            "code-over-lines",
            "a\n<%\n  local total = 1\n  local names = 2\n%>\nb\n",
            &[
                "1: \"a\\n\"",
                "3: local total = 1",
                "4:   local names = 2",
                "6: \"b\\n\"",
            ],
        ),
        // `<%-` takes the blanks before it, and `-%>` the blanks after it
        // and the end of the line
        made(
            "what-a-tag-takes",
            "a   <%- when (c) { -%>   \nb<% } -%>\nc <%= x -%>  \n  d\n",
            &[
                "1: \"a\"",
                "1: when (c) {",
                "2: \"b\"",
                "2: }",
                "3: \"c \"",
                "3: \"\\(x)\"",
                "4: \"  d\\n\"",
            ],
        ),
        // a `<%%` and a `%%>` are text, and a `%%>` in a tag is a `%>`
        made(
            "what-is-text-for-a-tag",
            "use <%% and %%> here\n<%= \"100%%>\" %>\n",
            &[
                "1: \"use <% and %> here\\n\"",
                "2: \"\\(\"100%>\")\"",
                "2: \"\\n\"",
            ],
        ),
        // A line may end with a carriage return and a line feed: it is the
        // end of the line all the same, and goes with a line that leaves
        // none. In text it is text.
        made(
            "lines-that-end-with-a-carriage-return",
            "one\r\n  <% when (c) { %>\r\ntwo\r\n<% } -%>  \r\nthree\r\n",
            &[
                "1: \"one\\r\\n\"",
                "2: when (c) {",
                "3: \"two\\r\\n\"",
                "4: }",
                "5: \"three\\r\\n\"",
            ],
        ),
        // a comment writes nothing, wherever it is
        made(
            "a-comment-in-a-line",
            "a <%# not this %>b\n",
            &["1: \"a \"", "1: \"b\\n\""],
        ),
        unmade("a-tag-that-is-not-closed", "a\nb <%= x\n", "invalid-template"),
        unmade(
            "a-tag-closed-only-by-text",
            "<% when (c) { %%>",
            "invalid-template",
        ),
        // What a template reads: each by its name, with what is told by
        // namespace, a name that is no name of Pkl's between backticks, a
        // mapping as an object and a list as a listing.
        Case {
            name: "what-a-template-reads".to_string(),
            kind: "roots".to_string(),
            source: String::new(),
            told: [
                ["app", "hostnames", "other", "[\"a.example\",\"b.example\"]"],
                ["app", "log-level", "String", "info"],
                ["app", "new", "Boolean", "true"],
                ["app", "port", "Int", "8443"],
                ["app", "ratio", "Float", "0.5"],
                [
                    "app",
                    "upstreams",
                    "other",
                    "{\"api\":{\"tags\":[],\"url\":\"http://10.0.0.5\",\"weight\":3},\"none\":{}}",
                ],
                ["my-ns", "a.b", "String", "a \"quoted\" one"],
            ]
            .iter()
            .map(|one| one.map(str::to_string))
            .collect(),
            properties: vec![["channel", "String", "beta"].map(str::to_string)],
            machine: [
                ["arch", "String", "arm64"],
                ["cores", "Int", "8"],
                ["cores_limit", "Float", "1.5"],
                ["cores_usable", "Int", "1"],
                ["fqdn", "String", "web-1"],
                ["hostname", "String", "web-1"],
                ["memory", "Int", "17179869184"],
                ["memory_usable", "Int", "17179869184"],
                ["os", "String", "linux"],
                ["os_version", "String", "6.8.0"],
            ]
            .iter()
            .map(|one| one.map(str::to_string))
            .collect(),
            expect: Outcome {
                result: "ok".to_string(),
                lines: Vec::new(),
                text: Some(
                    "local cfg = new Dynamic {\n  app = new Dynamic {\n    \
                     hostnames = new Listing { \"a.example\"; \"b.example\" }\n    \
                     `log-level` = \"info\"\n    `new` = true\n    port = 8443\n    ratio = 0.5\n    \
                     upstreams = new Dynamic { api = new Dynamic { tags = new Listing {}; url = \"http://10.0.0.5\"; weight = 3 }; none = new Dynamic {} }\n  }\n  \
                     `my-ns` = new Dynamic {\n    `a.b` = \"a \\\"quoted\\\" one\"\n  }\n}\n\
                     local pkg = new Dynamic {\n  name = \"app\"\n  publisher = \"a.example\"\n  version = \"1.4.0\"\n}\n\
                     local tree = new Dynamic {\n  root = \"/opt/pel\"\n  os = \"linux\"\n  arch = \"arm64\"\n  \
                     properties = new Dynamic {\n    channel = \"beta\"\n  }\n}\n\
                     local sys = new Dynamic {\n  domain = null\n  memory_limit = null\n  arch = \"arm64\"\n  cores = 8\n  \
                     cores_limit = 1.5\n  cores_usable = 1\n  fqdn = \"web-1\"\n  hostname = \"web-1\"\n  \
                     memory = 17179869184.b\n  memory_usable = 17179869184.b\n  os = \"linux\"\n  os_version = \"6.8.0\"\n}\n"
                        .to_string(),
                ),
            },
        },
        // with nothing told, and nothing of the machine but what is always
        // there, each is there still
        Case {
            name: "a-template-that-is-told-nothing".to_string(),
            kind: "roots".to_string(),
            source: String::new(),
            told: Vec::new(),
            properties: Vec::new(),
            machine: Vec::new(),
            expect: Outcome {
                result: "ok".to_string(),
                lines: Vec::new(),
                text: Some(
                    "local cfg = new Dynamic {\n}\n\
                     local pkg = new Dynamic {\n  name = \"app\"\n  publisher = \"a.example\"\n  version = \"1.4.0\"\n}\n\
                     local tree = new Dynamic {\n  root = \"/opt/pel\"\n  os = \"linux\"\n  arch = \"arm64\"\n  properties = new Dynamic {\n  }\n}\n\
                     local sys = new Dynamic {\n  cores_limit = null\n  domain = null\n  memory_limit = null\n}\n"
                        .to_string(),
                ),
            },
        },
    ]
}

vector_tests!("testdata/vectors/templates.json", Layout::Pretty);

/// A template is evaluated, and writes what it says: with what the tree
/// was told, the package, the tree and the machine each read by its name.
#[test]
fn a_template_writes_what_it_says_of_what_it_reads() {
    let source = "<%# The server's configuration. -%>\n\
# Written by ops for <%= pkg.publisher %>/<%= pkg.name %> <%= pkg.version %> in <%= tree.root %>.\n\
<% local scheme = if (cfg.app.debug) \"http\" else \"https\" %>\n\
server {\n  listen <%= cfg.app.port %><% when (!cfg.app.debug) { %> ssl<% } %>;\n  \
server_name <%= cfg.app.hostnames.join(\" \") %>;\n  \
error_log <%= tree.root %>/var/log/app.log <%= cfg.app.`log-level` %>;\n  \
workers <%= sys.cores_usable %>; # of <%= sys.cores %>, held to <%= sys.cores_limit ?? \"all\" %>\n  \
cache <%= (sys.memory_usable.toUnit(\"mib\").value / 4).toInt() %>m; # <%= sys.memory_limit ?? \"no limit\" %>\n\n  \
<% for (name, upstream in cfg.app.upstreams) { %>\n  location /<%= name %>/ {\n    proxy_pass <%= upstream.url %>;\n    \
<% when (upstream.weight > 1) { %>\n    # weight <%= upstream.weight %>\n    <% } %>\n  }\n  <% } %>\n}\n\
# on <%= sys.fqdn %> (<%= sys.domain ?? \"no domain\" %>), channel <%= tree.properties.channel %>, over <%= scheme %>, logging <%= cfg.logging.level %>\n";
    let written = render(source, &read(), "share/app/server.conf.otpl").unwrap();
    assert_eq!(
        written,
        "# Written by ops for a.example/app 1.4.0 in /opt/pel.\n\
server {\n  listen 8443 ssl;\n  server_name app.example.com www.example.com;\n  \
error_log /opt/pel/var/log/app.log info;\n  workers 2; # of 8, held to 2.5\n  cache 4096m; # no limit\n\n  \
location /api/ {\n    proxy_pass http://10.0.0.5:9000;\n    # weight 3\n  }\n  \
location /static/ {\n    proxy_pass http://10.0.0.6:9001;\n  }\n}\n\
# on web-1.example.com (no domain), channel beta, over https, logging warn\n"
    );
    // text that is awkward to write is written as it is
    let awkward = "path = \"C:\\Program Files\\app\"\t# a tab, and ^\\(a|b\\)\\.conf$\nmotto = 'naïve café — 日本語 ✓'\nno line at the end: <%= pkg.name %>";
    assert_eq!(
        render(awkward, &read(), "x").unwrap(),
        "path = \"C:\\Program Files\\app\"\t# a tab, and ^\\(a|b\\)\\.conf$\nmotto = 'naïve café — 日本語 ✓'\nno line at the end: app"
    );
    assert_eq!(render("", &read(), "x").unwrap(), "");
}

/// What cannot be evaluated is said with the template it is and the line
/// of it, and a template reads nothing of the machine but what it is given.
#[test]
fn a_template_that_cannot_be_evaluated_says_where() {
    for (source, code, said) in [
        // a setting that is not there, and a namespace that is not
        ("line one\n<%= cfg.app.prot %>\n", "pkl", "`prot`"),
        ("line one\n<%= cfg.app.prot %>\n", "pkl", "(line 2)"),
        ("<%= cfg.nope.x %>", "pkl", "(line 1)"),
        // in what is generated, at the line that is so
        (
            "a\nb\n<% for (x in cfg.app.hostnames) { %>\n<%= x.nope %>\n<% } %>\n",
            "pkl",
            "(line 4)",
        ),
        // it reads nothing: not the environment, and no file
        ("<%= read(\"env:HOME\") %>", "pkl", "env:HOME"),
        (
            "<%= read(\"file:///etc/hosts\") %>",
            "pkl",
            "file:///etc/hosts",
        ),
        (
            "<%= import(\"file:///etc/hosts.pkl\") %>",
            "pkl",
            "hosts.pkl",
        ),
        // nor anything over the network: it is refused, and nothing is asked
        (
            "<%= import(\"https://unreachable.invalid/x.pkl\") %>",
            "pkl",
            "unreachable.invalid",
        ),
        (
            "<%= read(\"https://unreachable.invalid/x\") %>",
            "pkl",
            "unreachable.invalid",
        ),
        // code that is not closed, and a tag that is not
        ("a\n<% when (true) { %>\nb\n", "pkl", "the template x.otpl"),
        ("a\n<%= open\n", "invalid-template", "x.otpl: line 2"),
    ] {
        let error = render(source, &read(), "x.otpl").unwrap_err();
        assert_eq!(pelz::Code::code(&error), code, "{source:?}: {error}");
        assert!(error.to_string().contains(said), "{source:?}: {error}");
        assert!(error.to_string().contains("x.otpl"), "{source:?}: {error}");
    }
}

/// Nothing is asked over the network to evaluate a template, whatever it
/// says: what would ask is refused, and a server that would be asked is
/// never reached.
#[test]
fn a_template_asks_nothing_of_the_network() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    for said in [
        format!("import(\"http://127.0.0.1:{port}/x.pkl\")"),
        format!("import(\"https://127.0.0.1:{port}/x.pkl\")"),
        format!("read(\"http://127.0.0.1:{port}/x\")"),
        format!("read?(\"https://127.0.0.1:{port}/x\")"),
        format!("import(\"package://127.0.0.1:{port}/x@1.0.0#/x.pkl\")"),
    ] {
        let source = format!("<%= {said} %>");
        // refused or not, nothing is asked: `read?` of what may not be read
        // is nothing, in some evaluators, and that is no request either
        let outcome = render(&source, &read(), "x.otpl");
        match listener.accept() {
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            other => panic!("{said} reached the network: {other:?}; it gave {outcome:?}"),
        }
    }
    // and the listener is one that would have heard
    let _heard = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    // which is there to be taken a moment after it is made
    let heard = (0..200).any(|_| {
        listener.accept().is_ok() || {
            std::thread::sleep(std::time::Duration::from_millis(5));
            false
        }
    });
    assert!(heard, "the listener heard nothing");
}
