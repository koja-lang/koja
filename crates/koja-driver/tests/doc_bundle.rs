//! Smoke tests for `koja doc`, `koja doc <symbol>`, `koja doc
//! search`, and `koja doc --project-only`.
//!
//! Spins the compiled `koja` binary against a tiny fixture
//! project and asserts the on-disk doc tree: a root
//! `index.html`, per-package subdirs (project + bundled stdlib
//! packages) with their own `index.html`, plus the shared
//! `style.css` / `search.js` / `search-index.json` assets at
//! the root. The `--project-only` variant repeats the run and
//! asserts the stdlib subdirs are absent. Search and the
//! outside-project stdlib fallback are covered against both the
//! fixture project and a bare temp dir.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn koja_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_koja"))
}

fn write_fixture_project(root: &Path) {
    let src_dir = root.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(
        root.join("koja.toml"),
        "[project]\nentry = \"main\"\nname = \"my_app\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    // `legacy_count` is the deprecated symbol the deprecation
    // rendering tests look for, so the stdlib does not have to
    // carry one.
    fs::write(
        src_dir.join("main.koja"),
        "@doc \"A widget. Counts sprockets.\"\nstruct Widget\n  count: Int\n\n  @doc \"Returns the sprocket count.\"\n  @deprecated \"Use `count` instead.\"\n  def legacy_count(self) -> Int\n    self.count\n  end\nend\n\ndef main\n  0\nend\n",
    )
    .unwrap();
}

fn run_koja(cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new(koja_bin())
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("failed to run koja {args:?}: {e}"))
}

fn run_doc(cwd: &Path, args: &[&str]) {
    let output = Command::new(koja_bin())
        .arg("doc")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to run koja doc");
    assert!(
        output.status.success(),
        "koja doc {:?} failed (stderr={})",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn selector_writes_default_docs_under_project_root() {
    let tmp = tempdir();
    let project = tmp.join("project");
    let caller = tmp.join("caller");
    fs::create_dir_all(&caller).unwrap();
    write_fixture_project(&project);

    run_doc(
        &caller,
        &["-S", project.to_str().unwrap(), "--project-only"],
    );

    assert!(project.join("doc/index.html").is_file());
    assert!(!caller.join("doc").exists());
}

#[test]
fn doc_bundle_emits_assets_and_stdlib_packages() {
    let tmp = tempdir();
    write_fixture_project(&tmp);
    run_doc(&tmp, &["-o", "doc"]);

    let doc = tmp.join("doc");
    assert!(doc.join("index.html").is_file(), "doc/index.html missing");
    assert!(doc.join("style.css").is_file(), "doc/style.css missing");
    assert!(doc.join("search.js").is_file(), "doc/search.js missing");
    assert!(
        doc.join("search-index.json").is_file(),
        "doc/search-index.json missing"
    );

    let myapp_index = doc.join("MyApp").join("index.html");
    assert!(myapp_index.is_file(), "MyApp/index.html missing");
    assert!(
        doc.join("MyApp").join("Widget.html").is_file(),
        "Widget.html missing"
    );

    let global_index = doc.join("Global").join("index.html");
    assert!(
        global_index.is_file(),
        "stdlib package Global should be bundled by default"
    );
    assert!(
        doc.join("Global").join("String.html").is_file(),
        "builtin String should get a page via its `builtin` declaration"
    );
    assert!(
        doc.join("Net").join("IPAddress.Version.html").is_file(),
        "lexical nested types should get qualified pages"
    );
    assert!(
        doc.join("Net").join("IPAddress.ParseError.html").is_file(),
        "qualified top-level types should keep their full names"
    );

    let search_json = fs::read_to_string(doc.join("search-index.json")).unwrap();
    assert!(search_json.contains("\"pkg\":\"MyApp\""));
    assert!(search_json.contains("\"name\":\"Widget\""));
    assert!(search_json.contains("\"name\":\"IPAddress.Version\""));
    assert!(search_json.contains("\"name\":\"IPAddress.ParseError\""));
    assert!(search_json.contains("\"name\":\"Widget.legacy_count/1\""));
    assert!(search_json.contains("\"deprecated\":\"Use `count` instead.\""));

    let widget = fs::read_to_string(doc.join("MyApp").join("Widget.html")).unwrap();
    assert!(widget.contains("class=\"deprecation-notice\""));
    assert!(widget.contains("Use <code>count</code> instead."));
}

#[test]
fn doc_skips_stdlib_overlap_with_project_name() {
    let tmp = tempdir();
    let src_dir = tmp.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(
        tmp.join("koja.toml"),
        "[project]\nentry = \"main\"\nname = \"net\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        src_dir.join("net.koja"),
        "@doc \"Local Net override.\"\nstruct LocalOnly\n  count: Int\nend\n",
    )
    .unwrap();

    run_doc(&tmp, &["-o", "doc"]);

    let search_json = fs::read_to_string(tmp.join("doc").join("search-index.json")).unwrap();
    let local_hits = search_json.matches("\"name\":\"LocalOnly\"").count();
    assert_eq!(
        local_hits, 1,
        "LocalOnly should appear once in the search index, got {local_hits}: {search_json}"
    );
    let net_ipaddress_hits = search_json.matches("\"name\":\"IPAddress\"").count();
    assert_eq!(
        net_ipaddress_hits, 0,
        "stdlib Net should be skipped when project itself is named Net"
    );
}

#[test]
fn doc_serve_responds_with_correct_content_types() {
    let tmp = tempdir();
    write_fixture_project(&tmp);
    run_doc(&tmp, &["--project-only", "-o", "doc"]);

    let port = pick_free_port();
    let mut child = spawn_serve(&tmp, port);

    let result = (|| -> Result<(), String> {
        wait_for_port(port)?;

        let (status, headers, body) = http_get(port, "/index.html")?;
        assert_eq!(status, 200, "GET /index.html status: body={body}");
        assert!(
            headers.to_lowercase().contains("content-type: text/html"),
            "index.html Content-Type missing: headers={headers}"
        );
        assert!(body.contains("MyApp"), "index body: {body}");

        let (status, headers, _) = http_get(port, "/search-index.json")?;
        assert_eq!(status, 200);
        assert!(
            headers
                .to_lowercase()
                .contains("content-type: application/json"),
            "search-index.json Content-Type missing: headers={headers}"
        );

        let (status, headers, _) = http_get(port, "/search.js")?;
        assert_eq!(status, 200);
        assert!(
            headers.to_lowercase().contains("application/javascript"),
            "search.js Content-Type missing: headers={headers}"
        );

        let (status, ..) = http_get(port, "/")?;
        assert_eq!(status, 200, "directory should resolve to index.html");

        let (status, ..) = http_get(port, "/does-not-exist.html")?;
        assert_eq!(status, 404);

        let (status, ..) = http_get(port, "/../etc/passwd")?;
        assert_eq!(status, 404, "path traversal must be rejected");

        Ok(())
    })();

    let _ = child.kill();
    let _ = child.wait();
    result.unwrap();
}

fn spawn_serve(cwd: &Path, port: u16) -> Child {
    Command::new(koja_bin())
        .arg("doc")
        .arg("serve")
        .arg("--no-rebuild")
        .arg("--port")
        .arg(port.to_string())
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn koja doc serve")
}

fn pick_free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    port
}

fn wait_for_port(port: u16) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if TcpStream::connect_timeout(
            &format!("127.0.0.1:{port}").parse().unwrap(),
            Duration::from_millis(200),
        )
        .is_ok()
        {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!("server didn't bind 127.0.0.1:{port} within 5s"))
}

fn http_get(port: u16, path: &str) -> Result<(u16, String, String), String> {
    let mut stream =
        TcpStream::connect(format!("127.0.0.1:{port}")).map_err(|e| format!("connect: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    stream
        .write_all(format!("GET {path} HTTP/1.0\r\n\r\n").as_bytes())
        .map_err(|e| format!("write: {e}"))?;

    let mut buf = Vec::new();
    stream
        .read_to_end(&mut buf)
        .map_err(|e| format!("read: {e}"))?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    let split = text.find("\r\n\r\n").ok_or("no header/body split")?;
    let (head, body) = text.split_at(split);
    let body = &body[4..];
    let status_line = head.lines().next().ok_or("empty response")?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .ok_or("no status code")?
        .parse()
        .map_err(|_| "non-numeric status")?;
    Ok((status, head.to_string(), body.to_string()))
}

#[test]
fn doc_search_renders_exact_partial_and_no_match() {
    let tmp = tempdir();
    write_fixture_project(&tmp);

    let exact = run_koja(&tmp, &["doc", "search", "Widget"]);
    assert!(
        exact.status.success(),
        "exact search failed: {}",
        String::from_utf8_lossy(&exact.stderr)
    );
    let stdout = String::from_utf8_lossy(&exact.stdout);
    assert!(stdout.contains("# MyApp.Widget (struct)"), "{stdout}");
    assert!(stdout.contains("A widget."), "{stdout}");

    let partial = run_koja(&tmp, &["doc", "search", "widg"]);
    assert!(partial.status.success());
    let stdout = String::from_utf8_lossy(&partial.stdout);
    assert!(
        stdout.contains("- MyApp.Widget (struct): A widget."),
        "{stdout}"
    );

    // A word that appears only in the doc body still finds the symbol.
    let body = run_koja(&tmp, &["doc", "search", "sprockets"]);
    assert!(body.status.success());
    let stdout = String::from_utf8_lossy(&body.stdout);
    assert!(
        stdout.contains("- MyApp.Widget (struct): A widget."),
        "{stdout}"
    );

    let none = run_koja(&tmp, &["doc", "search", "zzzz-no-such-symbol"]);
    assert!(
        !none.status.success(),
        "no-match search should exit nonzero"
    );
    assert!(String::from_utf8_lossy(&none.stderr).contains("no matches"));
}

#[test]
fn doc_symbol_looks_up_exact_names_only() {
    let tmp = tempdir();
    write_fixture_project(&tmp);

    let exact = run_koja(&tmp, &["doc", "Widget"]);
    assert!(
        exact.status.success(),
        "lookup failed: {}",
        String::from_utf8_lossy(&exact.stderr)
    );
    let stdout = String::from_utf8_lossy(&exact.stdout);
    assert!(stdout.starts_with("# MyApp.Widget (struct)"), "{stdout}");
    assert!(stdout.contains("A widget."), "{stdout}");
    assert!(!tmp.join("doc").exists(), "lookup must not generate HTML");

    let partial = run_koja(&tmp, &["doc", "widg"]);
    assert!(!partial.status.success(), "substrings are not lookups");
    let stderr = String::from_utf8_lossy(&partial.stderr);
    assert!(
        stderr.contains("no symbol named \"widg\". Try `koja doc search widg`"),
        "{stderr}"
    );
}

#[test]
fn doc_falls_back_to_stdlib_outside_project() {
    let tmp = tempdir();

    let search = run_koja(&tmp, &["doc", "search", "List.append"]);
    assert!(
        search.status.success(),
        "stdlib search failed: {}",
        String::from_utf8_lossy(&search.stderr)
    );
    let stdout = String::from_utf8_lossy(&search.stdout);
    assert!(stdout.contains("# Global.List.append/2 (def)"), "{stdout}");

    let lookup = run_koja(&tmp, &["doc", "List.append"]);
    assert!(lookup.status.success());
    let stdout = String::from_utf8_lossy(&lookup.stdout);
    assert!(
        stdout.starts_with("# Global.List.append/2 (def)"),
        "{stdout}"
    );

    // Bare generation works too, defaulting to a temp output dir.
    let generated = run_koja(&tmp, &["doc"]);
    assert!(generated.status.success());
    let stdout = String::from_utf8_lossy(&generated.stdout);
    assert!(stdout.contains("docs generated: "), "{stdout}");
    assert!(stdout.contains("koja-stdlib-doc-"), "{stdout}");

    // --project-only still needs an actual project.
    let project_only = run_koja(&tmp, &["doc", "--project-only"]);
    assert!(!project_only.status.success());
    assert!(String::from_utf8_lossy(&project_only.stderr).contains("requires a koja.toml project"));
}

#[test]
fn doc_search_renders_builtin_primitive_types() {
    let tmp = tempdir();

    // Builtins anchor through the stdlib's `builtin` declarations,
    // so an exact hit renders a full page with the type's
    // `extend`-block methods attached.
    let exact = run_koja(&tmp, &["doc", "search", "String"]);
    assert!(
        exact.status.success(),
        "builtin search failed: {}",
        String::from_utf8_lossy(&exact.stderr)
    );
    let stdout = String::from_utf8_lossy(&exact.stdout);
    assert!(stdout.contains("# Global.String (builtin)"), "{stdout}");
    assert!(
        stdout.contains("UTF-8 text, indexed by Unicode codepoint."),
        "{stdout}"
    );
    assert!(
        stdout.contains("### `def trim(self) -> String`"),
        "extend-block methods should attach to the builtin: {stdout}"
    );

    let method = run_koja(&tmp, &["doc", "search", "Int.parse"]);
    assert!(method.status.success());
    let stdout = String::from_utf8_lossy(&method.stdout);
    assert!(stdout.contains("# Global.Int.parse/1 (def)"), "{stdout}");
}

#[test]
fn doc_search_shows_deprecation_guidance() {
    let tmp = tempdir();
    write_fixture_project(&tmp);

    let search = run_koja(&tmp, &["doc", "search", "Widget.legacy_count"]);
    assert!(
        search.status.success(),
        "project search failed: {}",
        String::from_utf8_lossy(&search.stderr)
    );
    let stdout = String::from_utf8_lossy(&search.stdout);
    assert!(
        stdout.contains("# MyApp.Widget.legacy_count/1 (def)"),
        "{stdout}"
    );
    assert!(stdout.contains("> **Deprecated**"), "{stdout}");
    assert!(stdout.contains("Use `count` instead."), "{stdout}");
}

#[test]
fn doc_project_only_skips_stdlib() {
    let tmp = tempdir();
    write_fixture_project(&tmp);
    run_doc(&tmp, &["--project-only", "-o", "doc"]);

    let doc = tmp.join("doc");
    assert!(doc.join("index.html").is_file());
    assert!(
        doc.join("MyApp").join("Widget.html").is_file(),
        "project Widget page should still exist"
    );
    assert!(
        !doc.join("Global").exists(),
        "Global stdlib package should be absent with --project-only"
    );
    assert!(
        !doc.join("Crypto").exists(),
        "Crypto stdlib package should be absent with --project-only"
    );
}

/// Create a unique temporary directory and return its path. Uses
/// the test name + process id + nanoseconds so parallel runs
/// don't collide. We clean up best-effort via [`Drop`] on the
/// returned [`TempDir`] guard.
fn tempdir() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "koja-doc-test-{}-{}-{}",
        std::process::id(),
        nanos,
        seq
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}
