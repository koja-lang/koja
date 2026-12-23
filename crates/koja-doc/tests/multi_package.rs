//! Integration tests for the package-aware doc generator.
//!
//! Covers the full extract -> finalize -> render -> search-index
//! pipeline across multiple packages, including the
//! sort-by-tier-then-name guarantee, the per-package subdir
//! URLs in the search index, and the rendered output's wiring
//! of the new sidebar (search input, package dropdown, item
//! list).

use koja_ast::util::dedent;
use koja_doc::{
    DocProject, PackageKind, extract_items, finalize_project, render_builtin, render_enum,
    render_function, render_package_index, render_protocol, render_root_index, render_struct,
    search_index_json, terminal, terminal::SearchOutcome,
};
use koja_parser::ParseMode;

fn parse(src: &str) -> koja_ast::ast::File {
    let result = koja_parser::parse(&dedent(src), ParseMode::File);
    assert!(
        result.errors.is_empty(),
        "parse errors: {:?}",
        result.errors
    );
    result.ast
}

fn ingest(project: &mut DocProject, package: &str, kind: PackageKind, src: &str) {
    let ast = parse(src);
    extract_items(&ast, project, package, kind);
}

#[test]
fn overloads_keep_distinct_pages_and_member_anchors() {
    let mut project = DocProject::new("MyApp");
    ingest(
        &mut project,
        "MyApp",
        PackageKind::Project,
        "
        def choose(value: Int) -> Int
          value
        end

        def choose(left: Int, right: Int) -> Int
          left + right
        end

        def even?(value: Int) -> Bool
          value == 0
        end

        struct Counter
          value: Int

          def add(self, value: Int) -> Int
            self.value + value
          end

          def add(self, left: Int, right: Int) -> Int
            self.value + left + right
          end
        end
        ",
    );
    finalize_project(&mut project);

    let package = &project.packages[0];
    assert_eq!(package.functions.len(), 3);
    assert_eq!(package.functions[0].page_name(), "choose-1");
    assert_eq!(package.functions[1].page_name(), "choose-2");
    let predicate = package
        .functions
        .iter()
        .find(|f| f.name == "even?")
        .expect("predicate function should be extracted");
    assert_eq!(
        predicate.page_name(),
        "even-q-1",
        "`?` must not appear in a URL path"
    );
    assert_eq!(predicate.display_name(), "even?/1");
    let first_page = render_function(&package.functions[0], package, &project);
    assert!(first_page.contains("choose"));
    assert_eq!(
        first_page.matches("rail-item active").count(),
        1,
        "the sidebar should mark exactly the current overload active"
    );
    assert!(
        first_page.contains("choose/1"),
        "the active sidebar label should be arity-qualified"
    );

    let counter = &package.structs[0];
    let html = render_struct(counter, package, &project);
    assert!(html.contains("def-add-2"));
    assert!(html.contains("def-add-3"));
}

fn build_project() -> DocProject {
    let mut project = DocProject::new("MyApp");

    ingest(
        &mut project,
        "MyApp",
        PackageKind::Project,
        "
        @doc \"A counter for the app.\"
        struct Counter
          count: Int
        end

        extend Counter
          @doc \"Bump the counter by one.\"
          def bump
            self.count + 1
          end
        end

        @doc \"Top-level helper.\"
        def greet(name: String) -> String
          \"hi, #{name}\"
        end
        ",
    );

    ingest(
        &mut project,
        "Crypto",
        PackageKind::Stdlib,
        "
        @doc \"SHA-256 hasher.\"
        struct SHA256
          state: List<Int>
        end

        extend SHA256
          @doc \"Finalize the digest.\"
          def digest
            self.state
          end
        end
        ",
    );

    ingest(
        &mut project,
        "Global",
        PackageKind::Stdlib,
        "
        @doc \"A generic list.\"
        struct List<T>
          items: T
        end
        ",
    );

    ingest(
        &mut project,
        "Helper",
        PackageKind::Dependency,
        "
        @doc \"Helper utility.\"
        def assist
          1
        end
        ",
    );

    finalize_project(&mut project);
    project
}

#[test]
fn packages_sort_project_then_deps_then_stdlib() {
    let project = build_project();
    let names: Vec<&str> = project.packages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["MyApp", "Helper", "Crypto", "Global"]);
}

#[test]
fn items_sort_alphabetically_within_each_package() {
    let project = build_project();
    let crypto = project.find_package("Crypto").expect("Crypto present");
    let crypto_names: Vec<&str> = crypto.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(crypto_names, vec!["SHA256"]);

    let myapp = project.find_package("MyApp").expect("MyApp present");
    let myapp_names: Vec<&str> = myapp.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(myapp_names, vec!["Counter", "greet/1"]);
}

#[test]
fn nested_types_keep_full_names_and_deprecation_metadata() {
    let mut project = DocProject::new("Net");
    ingest(
        &mut project,
        "Net",
        PackageKind::Project,
        "
        @doc \"An IP address.\"
        struct IPAddress
          bytes: Binary

          @doc \"The address version.\"
          @deprecated \"Use `AddressFamily` instead.\"
          enum Version
            V4
            V6
          end

          @doc false
          struct Internal
            @doc \"A visible child of a hidden owner page.\"
            enum Child
              One
            end
          end

          priv struct Hidden
            enum Secret
              One
            end
          end

          @doc \"Formats an address.\"
          protocol Format
            def format_address(self, address: IPAddress) -> String
          end

          @doc \"The unspecified address.\"
          const ANY = IPAddress{bytes: <<0, 0, 0, 0>>}

          priv const secret = 1
        end

        @doc \"The loopback address.\"
        const IPAddress.LOOPBACK = IPAddress{bytes: <<127, 0, 0, 1>>}

        @doc \"An invalid address.\"
        enum IPAddress.ParseError
          Invalid(String)
        end

        @doc \"Parses an address.\"
        protocol IPAddress.Parse
          def parse_address(self, text: String) -> IPAddress
        end

        extend IPAddress.Version
          @doc \"Returns the old version label.\"
          @deprecated \"Use `label` instead.\"
          def legacy(self) -> String
            \"old\"
          end
        end
        ",
    );
    ingest(
        &mut project,
        "Addon",
        PackageKind::Dependency,
        "
        extend Net.IPAddress.Version
          @doc \"Returns an external label.\"
          def external_label(self) -> String
            \"external\"
          end
        end
        ",
    );
    finalize_project(&mut project);

    let net = project.find_package("Net").expect("Net present");
    let names: Vec<&str> = net.items.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "IPAddress",
            "IPAddress.ANY",
            "IPAddress.Format",
            "IPAddress.Internal.Child",
            "IPAddress.LOOPBACK",
            "IPAddress.Parse",
            "IPAddress.ParseError",
            "IPAddress.Version",
        ]
    );
    let constant_names: Vec<&str> = net
        .constants
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    assert_eq!(constant_names, vec!["IPAddress.ANY", "IPAddress.LOOPBACK"]);
    assert_eq!(
        net.constants[0].doc.as_deref(),
        Some("The unspecified address.")
    );
    let protocol_names: Vec<&str> = net
        .protocols
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    assert_eq!(protocol_names, vec!["IPAddress.Format", "IPAddress.Parse"]);

    let version = net
        .enums
        .iter()
        .find(|item| item.name == "IPAddress.Version")
        .expect("nested version enum");
    assert_eq!(
        version.deprecated.as_deref(),
        Some("Use `AddressFamily` instead.")
    );
    let functions: Vec<&str> = version
        .functions
        .iter()
        .map(|function| function.name.as_str())
        .collect();
    assert_eq!(functions, vec!["external_label", "legacy"]);
    assert_eq!(
        version.functions[1].deprecated.as_deref(),
        Some("Use `label` instead.")
    );

    let html = render_enum(version, net, &project);
    assert!(html.contains("IPAddress.Version"));
    assert!(html.contains("class=\"deprecation-notice\""));
    assert!(html.contains("Use <code>AddressFamily</code> instead."));
    assert!(html.contains("Use <code>label</code> instead."));
    let legacy_notice = html.find("Use <code>label</code> instead.").unwrap();
    let legacy_signature = html.find("<span class=\"fn\">legacy</span>").unwrap();
    assert!(legacy_notice < legacy_signature);

    let package_html = render_package_index(net, &project);
    assert!(package_html.contains("href=\"IPAddress.Version.html\""));
    assert!(package_html.contains("class=\"deprecated-badge\">deprecated</span>"));

    let json = search_index_json(&project);
    assert!(json.contains("\"name\":\"IPAddress.Version\""));
    assert!(json.contains("\"url\":\"Net/IPAddress.Version.html\""));
    assert!(json.contains("\"deprecated\":\"Use `AddressFamily` instead.\""));
    assert!(json.contains("\"name\":\"IPAddress.ParseError\""));
    assert!(json.contains("\"deprecated\":null"));

    let SearchOutcome::Hits(version_doc) = terminal::search(&project, "IPAddress.Version") else {
        panic!("expected nested type hit");
    };
    assert!(version_doc.contains("> **Deprecated**\n>\n> Use `AddressFamily` instead."));
    assert!(version_doc.contains("### `def legacy(self) -> String`"));
    assert!(version_doc.contains("> **Deprecated**\n>\n> Use `label` instead."));

    let SearchOutcome::Hits(legacy_doc) = terminal::search(&project, "IPAddress.Version.legacy")
    else {
        panic!("expected deprecated function hit");
    };
    assert!(legacy_doc.contains("> **Deprecated**\n>\n> Use `label` instead."));
    assert!(!legacy_doc.contains("## Deprecated"));

    let SearchOutcome::Hits(version_list) = terminal::search(&project, "Version") else {
        panic!("expected nested type list");
    };
    assert!(version_list.contains("- Net.IPAddress.Version (enum, deprecated)"));
}

#[test]
fn experimental_metadata_reaches_extract_json_terminal_and_html() {
    let mut project = DocProject::new("Trace");
    ingest(
        &mut project,
        "Trace",
        PackageKind::Project,
        "
        @doc \"A span handle.\"
        @experimental \"\"\"
        The span record shape is not final.
        \"\"\"
        struct Span
          id: Int

          @doc \"Ends the span.\"
          @experimental
          def finish(self) -> Int
            self.id
          end
        end

        @doc \"A stable helper.\"
        def stable() -> Int
          1
        end
        ",
    );
    finalize_project(&mut project);

    let trace = project.find_package("Trace").expect("Trace present");
    let span = trace
        .structs
        .iter()
        .find(|item| item.name == "Span")
        .expect("Span struct");
    assert_eq!(
        span.experimental
            .as_ref()
            .and_then(|tag| tag.message.as_deref()),
        Some("The span record shape is not final.")
    );
    let finish = &span.functions[0];
    assert_eq!(finish.name, "finish");
    assert!(finish.experimental.is_some());
    assert!(finish.experimental.as_ref().unwrap().message.is_none());
    let stable = trace
        .functions
        .iter()
        .find(|item| item.name == "stable")
        .expect("stable fn");
    assert!(stable.experimental.is_none());
    let span_item = trace
        .items
        .iter()
        .find(|item| item.name == "Span")
        .expect("Span item");
    assert!(span_item.experimental.is_some());

    let json = search_index_json(&project);
    assert!(json.contains(
        "\"name\":\"Span\",\"kind\":\"struct\",\"url\":\"Trace/Span.html\",\
         \"brief\":\"A span handle.\",\"deprecated\":null,\
         \"experimental\":{\"message\":\"The span record shape is not final.\"}"
    ));
    assert!(json.contains("\"name\":\"Span.finish/1\""));
    assert!(json.contains("\"experimental\":{\"message\":null}"));
    assert!(json.contains("\"name\":\"stable/0\""));
    assert!(json.contains("\"experimental\":null"));

    let SearchOutcome::Hits(span_doc) = terminal::search(&project, "Trace.Span") else {
        panic!("expected struct hit");
    };
    assert!(span_doc.starts_with(
        "# Trace.Span (struct)\n\n> **Experimental**\n>\n> The span record shape is not final.\n"
    ));
    assert!(span_doc.contains(
        "### `def finish(self) -> Int`\n\n> **Experimental**\n>\n> May change in a later release.\n"
    ));

    let SearchOutcome::Hits(list) = terminal::search(&project, "fin") else {
        panic!("expected list");
    };
    assert!(list.contains("- Trace.Span.finish/1 (def, experimental): Ends the span.\n"));

    let html = render_struct(span, trace, &project);
    assert!(html.contains("class=\"experimental-badge\">experimental</span>"));
    assert!(html.contains("class=\"experimental-notice\""));
    assert!(html.contains("The span record shape is not final."));
    assert!(html.contains("<p>May change in a later release.</p>"));
    let finish_notice = html.find("<p>May change in a later release.</p>").unwrap();
    let finish_signature = html.find("<span class=\"fn\">finish</span>").unwrap();
    assert!(finish_notice < finish_signature);
    assert!(!html.contains("deprecation-notice"));
    assert!(html.contains("<span class=\"rail-kind\">experimental</span>"));

    let package_html = render_package_index(trace, &project);
    assert!(package_html.contains("class=\"experimental-badge\">experimental</span>"));
}

#[test]
fn search_index_includes_items_and_methods() {
    let project = build_project();
    let json = search_index_json(&project);

    assert!(json.contains("\"pkg\":\"MyApp\""));
    assert!(json.contains("\"name\":\"Counter\""));
    assert!(json.contains("\"url\":\"MyApp/Counter.html\""));
    assert!(json.contains("\"name\":\"Counter.bump/0\""));
    assert!(json.contains("\"url\":\"MyApp/Counter.html#def-bump-0\""));
    assert!(json.contains("\"pkg\":\"Crypto\""));
    assert!(json.contains("\"url\":\"Crypto/SHA256.html#def-digest-0\""));
    assert!(json.contains("\"pkg\":\"Helper\""));
    assert!(json.contains("\"url\":\"Helper/assist-0.html\""));
}

#[test]
fn root_index_renders_package_roster() {
    let project = build_project();
    let html = render_root_index(&project);

    assert!(html.contains("MyApp/index.html"));
    assert!(html.contains("Crypto/index.html"));
    assert!(html.contains("Global/index.html"));
    assert!(html.contains("Helper/index.html"));
    assert!(html.contains("<span class=\"item-kind\">project</span>"));
    assert!(html.contains("<span class=\"item-kind\">stdlib</span>"));
    assert!(html.contains("<span class=\"item-kind\">dependency</span>"));
    assert!(html.contains("id=\"doc-search\""));
    assert!(html.contains("data-root-prefix=\"\""));
}

#[test]
fn package_index_links_back_to_root_assets() {
    let project = build_project();
    let crypto = project.find_package("Crypto").expect("Crypto present");
    let html = render_package_index(crypto, &project);

    assert!(html.contains("data-root-prefix=\"../\""));
    assert!(html.contains("href=\"../style.css\""));
    assert!(html.contains("src=\"../search.js\""));
    assert!(html.contains("src=\"../doc.js\""));
    assert!(html.contains("href=\"SHA256.html\""));
    assert!(html.contains("class=\"package-select\""));
    assert!(html.contains("value=\"../MyApp/index.html\""));
}

#[test]
fn private_functions_are_hidden_everywhere() {
    let mut project = DocProject::new("Vis");
    ingest(
        &mut project,
        "Vis",
        PackageKind::Project,
        "
        priv def helper_top
          1
        end

        def public_top
          1
        end

        struct Container
          count: Int

          priv def helper_decl
            self.count
          end

          def public_decl
            self.count
          end
        end

        enum Color
          Red
          Blue

          priv def helper_enum
            1
          end

          def public_enum
            2
          end
        end

        extend Container
          priv def helper_impl
            self.count
          end

          def public_impl
            self.count
          end
        end
        ",
    );
    finalize_project(&mut project);

    let vis = project.find_package("Vis").expect("Vis present");

    let fn_names: Vec<&str> = vis.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(fn_names, vec!["public_top"], "top-level priv def leaked");

    let container = vis
        .structs
        .iter()
        .find(|s| s.name == "Container")
        .expect("Container");
    let methods: Vec<&str> = container
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(
        methods,
        vec!["public_decl", "public_impl"],
        "priv decl-block or impl fn leaked: {methods:?}"
    );

    let color = vis.enums.iter().find(|e| e.name == "Color").expect("Color");
    let enum_methods: Vec<&str> = color.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        enum_methods,
        vec!["public_enum"],
        "priv enum decl-block fn leaked: {enum_methods:?}"
    );
}

#[test]
fn private_decls_are_hidden_everywhere() {
    let mut project = DocProject::new("Vis");
    ingest(
        &mut project,
        "Vis",
        PackageKind::Project,
        "
        priv struct HiddenStruct
          value: Int
        end

        struct OpenStruct
          value: Int
        end

        priv enum HiddenEnum
          One
        end

        enum OpenEnum
          One
        end

        priv protocol HiddenProto
          def op(self) -> Int
        end

        protocol OpenProto
          def op(self) -> Int
        end

        priv const HIDDEN_LIMIT: Int = 1

        const OPEN_LIMIT: Int = 1

        extend HiddenStruct
          def poke(self) -> Int
            self.value
          end
        end
        ",
    );
    finalize_project(&mut project);

    let vis = project.find_package("Vis").expect("Vis present");
    let item_names: Vec<&str> = vis.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(
        item_names,
        vec!["OPEN_LIMIT", "OpenEnum", "OpenProto", "OpenStruct"],
        "a priv decl leaked into the doc roster"
    );

    // The extend on the undocumented private target is dropped, not
    // misrouted onto some other item.
    assert!(
        vis.structs.iter().all(|s| s.functions.is_empty()),
        "extend methods on a priv target leaked"
    );
}

#[test]
fn struct_page_links_methods_and_other_packages() {
    let project = build_project();
    let crypto = project.find_package("Crypto").expect("Crypto present");
    let sha = crypto
        .structs
        .iter()
        .find(|s| s.name == "SHA256")
        .expect("SHA256");
    let html = render_struct(sha, crypto, &project);

    assert!(html.contains("id=\"def-digest-0\""));
    assert!(html.contains("href=\"#def-digest-0\""));
    assert!(html.contains("value=\"../MyApp/index.html\""));
    assert!(html.contains("data-root-prefix=\"../\""));
    // Signatures render pre-highlighted.
    assert!(html.contains("<span class=\"kw\">def</span>"));
    // Even a small page renders its "on this page" TOC.
    assert!(html.contains("On this page"));
}

#[test]
fn terminal_search_covers_exact_partial_and_none() {
    let project = build_project();

    let SearchOutcome::Hits(full) = terminal::search(&project, "counter") else {
        panic!("expected exact hit");
    };
    assert!(full.starts_with("# MyApp.Counter (struct)\n"));
    assert!(full.contains("A counter for the app."));
    assert!(full.contains("### `def bump()`"));
    assert!(
        full.contains(
            "## Also matched\n\n- MyApp.Counter.bump/0 (def): Bump the counter by one.\n"
        )
    );

    let SearchOutcome::Hits(function) = terminal::search(&project, "Counter.bump") else {
        panic!("expected function hit");
    };
    assert!(function.starts_with("# MyApp.Counter.bump/0 (def)\n"));
    assert!(function.contains("```koja\ndef bump()\n```"));

    let SearchOutcome::Hits(list) = terminal::search(&project, "s") else {
        panic!("expected partial hits");
    };
    assert!(list.contains("- Crypto.SHA256 (struct): SHA-256 hasher."));
    assert!(list.contains("- Helper.assist/0 (def): Helper utility."));

    assert!(matches!(
        terminal::search(&project, "nope"),
        SearchOutcome::NoMatches
    ));
}

#[test]
fn big_struct_page_gets_on_this_page_toc() {
    let mut project = DocProject::new("Big");
    ingest(
        &mut project,
        "Big",
        PackageKind::Project,
        "
        @doc \"Connection pool.\"
        struct Pool
          size: Int

          def checkout(self, timeout: Int) -> Int ! String
            self.size
          end

          def release(self) -> Int
            self.size
          end

          def stats(self) -> Int
            self.size
          end
        end
        ",
    );
    finalize_project(&mut project);

    let big = project.find_package("Big").expect("Big present");
    let pool = big.structs.iter().find(|s| s.name == "Pool").expect("Pool");
    let html = render_struct(pool, big, &project);

    assert!(html.contains("On this page"));
    assert!(html.contains("href=\"#fields\""));
    assert!(html.contains("href=\"#def-checkout-2\""));
    // The fallible spelling survives into the rendered signature.
    assert!(html.contains("! <span class=\"ty\">String</span>"));
}

/// A stdlib-shaped project: protocols and builtins in `Global`, a
/// header conformance, same-package and cross-package impls, and a
/// conditional impl.
fn build_conformance_project() -> DocProject {
    let mut project = DocProject::new("MyApp");

    ingest(
        &mut project,
        "Global",
        PackageKind::Stdlib,
        "
        @doc \"Bit operations.\"
        protocol Bitwise
          @doc \"Returns the bitwise AND of `self` and `other`.\"
          def band(self, other: Self) -> Self
        end

        @doc \"Equality comparison.\"
        protocol Equality
          @doc \"Returns `true` when `self` and `other` are equal.\"
          def equals?(self, other: Self) -> Bool
        end

        @doc \"A 64-bit integer.\"
        builtin Int
          @doc \"Adds one.\"
          @intrinsic
          def succ(self) -> Int
        end

        @doc \"A growable list.\"
        builtin List<T>
        end

        impl Bitwise for Int
          @intrinsic
          def band(self, other: Int) -> Int
        end

        impl Equality for List<T: Equality>
          @doc \"Compares element by element.\"
          def equals?(self, other: List<T>) -> Bool
            true
          end
        end
        ",
    );

    ingest(
        &mut project,
        "MyApp",
        PackageKind::Project,
        "
        @doc \"A point.\"
        struct Point: Equality
          x: Int

          def equals?(self, other: Point) -> Bool
            self.x == other.x
          end

          @doc \"Moves right.\"
          def shift(self) -> Point
            self
          end
        end

        @doc \"A shade.\"
        enum Shade: Missing.Protocol
          Light
          Dark

          def describe(self) -> String
            \"shade\"
          end
        end

        @doc \"Bit shifting.\"
        protocol Shifty
          @doc \"Shifts left by one.\"
          def shl(self) -> Self
        end

        impl Shifty for Global.Int
          @doc \"App-local shifting.\"
          def shl(self) -> Int
            self
          end
        end
        ",
    );

    finalize_project(&mut project);
    project
}

#[test]
fn header_conformance_moves_requirements_and_inherits_docs() {
    let project = build_conformance_project();
    let app = project.find_package("MyApp").expect("MyApp present");
    let point = app
        .structs
        .iter()
        .find(|s| s.name == "Point")
        .expect("Point");

    let inherent: Vec<&str> = point.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(inherent, vec!["shift"], "requirement stayed inherent");

    assert_eq!(point.conformances.len(), 1);
    let equality = &point.conformances[0];
    assert_eq!(
        equality.protocol, "Global.Equality",
        "a resolved protocol shows its package"
    );
    assert_eq!(
        equality.protocol_href.as_deref(),
        Some("Global/Equality.html")
    );
    assert_eq!(equality.condition, None);
    assert_eq!(equality.functions.len(), 1);
    assert_eq!(equality.functions[0].name, "equals?");
    assert_eq!(
        equality.functions[0].doc.as_deref(),
        Some("Returns `true` when `self` and `other` are equal."),
        "an undocumented implementation inherits the requirement doc"
    );

    let html = render_struct(point, app, &project);
    assert!(html.contains("id=\"conforms-to\""));
    assert!(html.contains("href=\"../Global/Equality.html\">Global.Equality</a>"));
    assert!(html.contains("id=\"impl-Global-Equality\""));
    assert!(html.contains("id=\"def-equals-q-2\""));
    let conforms = html.find("id=\"conforms-to\"").unwrap();
    let functions = html.find("id=\"functions\"").unwrap();
    assert!(
        conforms < functions,
        "conformances render before inherent functions"
    );
    assert!(html.contains("href=\"#conforms-to\""));
    assert!(html.contains("href=\"#functions\""));
}

#[test]
fn impls_from_same_and_other_packages_land_on_the_target() {
    let project = build_conformance_project();
    let global = project.find_package("Global").expect("Global present");
    let int = global
        .builtins
        .iter()
        .find(|b| b.name == "Int")
        .expect("Int");

    let conformances: Vec<(&str, Option<&str>, Option<&str>)> = int
        .conformances
        .iter()
        .map(|c| {
            (
                c.protocol.as_str(),
                c.protocol_href.as_deref(),
                c.functions[0].doc.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        conformances,
        vec![
            (
                "Global.Bitwise",
                Some("Global/Bitwise.html"),
                Some("Returns the bitwise AND of `self` and `other`."),
            ),
            (
                "MyApp.Shifty",
                Some("MyApp/Shifty.html"),
                Some("App-local shifting."),
            ),
        ],
        "same-package and cross-package impls both land on Int"
    );
    let inherent: Vec<&str> = int.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(inherent, vec!["succ"]);

    let html = render_builtin(int, global, &project);
    assert!(html.contains("href=\"../Global/Bitwise.html\">Global.Bitwise</a>"));
    assert!(html.contains("href=\"../MyApp/Shifty.html\">MyApp.Shifty</a>"));
    assert!(html.contains("id=\"def-band-2\""));
    assert!(html.contains("id=\"def-shl-1\""));
}

#[test]
fn conditional_impl_renders_its_condition() {
    let project = build_conformance_project();
    let global = project.find_package("Global").expect("Global present");
    let list = global
        .builtins
        .iter()
        .find(|b| b.name == "List")
        .expect("List");

    assert_eq!(list.conformances.len(), 1);
    let equality = &list.conformances[0];
    assert_eq!(equality.protocol, "Global.Equality");
    assert_eq!(equality.condition.as_deref(), Some("T: Equality"));
    assert_eq!(
        equality.functions[0].doc.as_deref(),
        Some("Compares element by element.")
    );

    let html = render_builtin(list, global, &project);
    assert!(html.contains("<span class=\"conformance-condition\">where T: Equality</span>"));

    let SearchOutcome::Hits(text) = terminal::search(&project, "List") else {
        panic!("expected List hit");
    };
    assert!(text.contains("\n## Conforms to\n\n### Global.Equality where T: Equality\n"));
    assert!(text.contains("\n#### `def equals?(self, other: List<T>) -> Bool`\n"));
}

#[test]
fn protocol_page_lists_implementors() {
    let project = build_conformance_project();
    let global = project.find_package("Global").expect("Global present");
    let equality = global
        .protocols
        .iter()
        .find(|p| p.name == "Equality")
        .expect("Equality");

    let implementors: Vec<(&str, &str, Option<&str>)> = equality
        .implementors
        .iter()
        .map(|i| {
            (
                i.package.as_str(),
                i.type_name.as_str(),
                i.condition.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        implementors,
        vec![
            ("Global", "List", Some("T: Equality")),
            ("MyApp", "Point", None),
        ]
    );

    let html = render_protocol(equality, global, &project);
    assert!(html.contains("id=\"implemented-by\""));
    assert!(
        html.contains("href=\"../Global/List.html\">Global.List</a>"),
        "every implementor is package qualified"
    );
    assert!(html.contains("href=\"../MyApp/Point.html\">MyApp.Point</a>"));
    assert!(html.contains("<span class=\"item-kind\">builtin</span>"));
    assert!(html.contains("<span class=\"item-brief\">A point.</span>"));
    assert!(html.contains("href=\"#implemented-by\""));

    let SearchOutcome::Hits(text) = terminal::search(&project, "Equality") else {
        panic!("expected Equality hit");
    };
    assert!(
        text.contains("\n## Implemented by\n\n- Global.List where T: Equality\n- MyApp.Point\n")
    );
}

#[test]
fn search_index_covers_conformance_functions() {
    let project = build_conformance_project();
    let json = search_index_json(&project);

    assert!(json.contains("\"name\":\"Int.band/2\""));
    assert!(json.contains("\"url\":\"Global/Int.html#def-band-2\""));
    assert!(json.contains("\"name\":\"Point.equals?/2\""));
    assert!(json.contains("\"url\":\"MyApp/Point.html#def-equals-q-2\""));

    let SearchOutcome::Hits(text) = terminal::search(&project, "Int.band") else {
        panic!("expected Int.band hit");
    };
    assert!(text.starts_with("# Global.Int.band/2 (def)\n"));
}

#[test]
fn undocumented_protocol_renders_by_name_only() {
    let project = build_conformance_project();
    let app = project.find_package("MyApp").expect("MyApp present");
    let shade = app.enums.iter().find(|e| e.name == "Shade").expect("Shade");

    assert_eq!(shade.conformances.len(), 1);
    let missing = &shade.conformances[0];
    assert_eq!(missing.protocol, "Missing.Protocol");
    assert_eq!(missing.protocol_href, None);
    assert!(missing.functions.is_empty());
    let inherent: Vec<&str> = shade.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(inherent, vec!["describe"], "header functions stay inherent");

    let html = render_enum(shade, app, &project);
    assert!(html.contains("id=\"impl-Missing-Protocol\""));
    assert!(html.contains("Missing.Protocol"));
    assert!(
        !html.contains("Missing/Protocol.html"),
        "no page link for an undocumented protocol"
    );
}

#[test]
fn field_defaults_render_constant_reads_as_written() {
    let mut project = DocProject::new("MyApp");
    ingest(
        &mut project,
        "MyApp",
        PackageKind::Project,
        "
        const MAX = 10

        struct Limits
          bare: Int = MAX
          dotted: Int = Net.limit
          nested: List<Int> = [MAX, Net.limit]
        end
        ",
    );
    let app = project.find_package("MyApp").expect("MyApp present");
    let limits = app
        .structs
        .iter()
        .find(|s| s.name == "Limits")
        .expect("Limits");

    let defaults: Vec<Option<&str>> = limits.fields.iter().map(|f| f.default.as_deref()).collect();
    assert_eq!(
        defaults,
        vec![Some("MAX"), Some("Net.limit"), Some("[MAX, Net.limit]")]
    );
}

#[test]
fn field_defaults_render_function_references_as_written() {
    let mut project = DocProject::new("MyApp");
    ingest(
        &mut project,
        "MyApp",
        PackageKind::Project,
        "
        def plain(code: Int) -> Int
          code
        end

        struct Hooks
          bare: fn (Int) -> Int = &plain/1
          dotted: fn (Int) -> Int = &Net.plain/1
        end
        ",
    );
    let app = project.find_package("MyApp").expect("MyApp present");
    let hooks = app
        .structs
        .iter()
        .find(|s| s.name == "Hooks")
        .expect("Hooks");

    let defaults: Vec<Option<&str>> = hooks.fields.iter().map(|f| f.default.as_deref()).collect();
    assert_eq!(defaults, vec![Some("&plain/1"), Some("&Net.plain/1")]);
}
