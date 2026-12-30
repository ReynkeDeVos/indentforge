use indentforge::format;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use tempfile::tempdir;

/// Without the cache, so that tests neither read nor change the one of the current user.
fn indentforge() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_indentforge"));
    command.arg("--no-cache");
    command
}

fn stable(name: &str, input: &str) -> String {
    let dir = tempdir().unwrap();
    let path = dir.path().join(name);
    let output = format(&path, input, None).unwrap();
    assert_eq!(format(&path, &output, None).unwrap(), output, "{name}");
    output
}

#[test]
fn web_defaults() {
    assert!(!stable("test.js", "if(x) returnValue();").contains('{'));
    for (name, input, expected) in [
        (
            "test.js",
            "const hello=x=>'Hello '+x",
            r#"const hello = (x) => "Hello " + x;"#,
        ),
        ("test.ts", "let x:number=1", "let x: number = 1;"),
        ("test.json", r#"{"a":1}"#, r#"{ "a": 1 }"#),
        ("test.css", ".x{color:red}", ".x {\n  color: red;\n}"),
        (
            "test.html",
            "<script>const a=1;</script>",
            "<script>\n  const a = 1;\n</script>",
        ),
    ] {
        assert_eq!(stable(name, input), format!("{expected}\n"), "{name}");
    }
}

#[test]
fn xml_data_and_attributes() {
    let text = r#"<?xml version="1.0"?><Project Sdk="Microsoft.NET.Sdk"><ItemGroup><PackageReference Include="A" Version="1"/></ItemGroup><Name>a &amp; <B/> b</Name><Doc xml:space="preserve">  <X/> </Doc></Project>"#;
    let out = stable("App.csproj", text);
    assert!(out.contains("\n  <ItemGroup>\n    <PackageReference"));
    assert!(out.contains("a &amp; <B/> b"));
    assert!(out.contains("  <X/> "));
    assert_eq!(
        stable(
            "App.xml",
            "<?xml-stylesheet type='text/xsl' href='a.xsl'?><Doc/>"
        ),
        "<?xml-stylesheet type='text/xsl' href='a.xsl'?>\n<Doc />\n"
    );
    assert!(stable("App.resx", "<A><![CDATA[  <x/> ]]></A>").contains("<![CDATA[  <x/> ]]>"));
}

#[test]
fn wrap_both_languages() {
    let call = "userService.CreateUser(firstName, lastName, emailAddress, phoneNumber, postalAddress, preferredLanguage);";
    let method = format!("void Save(){{{call}}}");
    let tag = r#"<button class="primary-button" title="Save changes to your profile" disabled="@isSaving" @onclick="Save">Save</button>"#;
    let component = stable("Test.razor", &format!("{tag}\n@code {{ {method} }}"));
    assert!(component.contains("<button\n    class="), "{component}");
    let class = stable("Test.cs", &format!("class Foo {{ {method} }}"));
    assert!(class.contains("CreateUser(\n            firstName,"));
    assert!(component.ends_with(&class["class Foo".len()..]));
}

#[test]
fn editorconfig_stdin_and_no_overwrite() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join(".editorconfig"),
        "root=true\n[*.{cs,razor}]\nindent_size=2\nend_of_line=crlf\n",
    )
    .unwrap();
    fs::write(
        root.join("src/.editorconfig"),
        "[*.cs]\ncsharp_new_line_before_open_brace=none\ninsert_final_newline=false\n",
    )
    .unwrap();
    let name = "src/Space Name.cs";
    fs::write(root.join(name), "class Invalid{").unwrap();
    let format_buffer = || {
        let mut child = indentforge()
            .current_dir(root)
            .args(["--stdin-filepath", name])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"class Demo{int x;}")
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        out.stdout
    };
    assert_eq!(format_buffer(), b"class Demo {\r\n  int x;\r\n}");
    fs::write(root.join(".indentforgeignore"), "/src/*.cs\n").unwrap();
    assert_eq!(format_buffer(), b"class Demo{int x;}");
    assert!(
        indentforge()
            .current_dir(root)
            .args(["--write", name])
            .status()
            .unwrap()
            .success()
    );
    fs::write(root.join("src/.indentforgeignore"), "!Space Name.cs\n").unwrap();
    assert_eq!(format_buffer(), b"class Demo {\r\n  int x;\r\n}");
    let error = indentforge()
        .current_dir(root)
        .args(["--write", name])
        .output()
        .unwrap();
    assert_eq!(error.status.code(), Some(2));
    assert_eq!(
        fs::read_to_string(root.join(name)).unwrap(),
        "class Invalid{"
    );
}

#[test]
fn explicit_paths_respect_indentforgeignore() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("Snapshots")).unwrap();
    fs::write(root.join(".indentforgeignore"), "Snapshots/\n/skip.cs\n").unwrap();
    let source = b"class C{int x;}";
    for path in ["Snapshots/Test.cs", "skip.cs", "keep.cs"] {
        fs::write(root.join(path), source).unwrap();
    }
    let run = |args: &[&str]| indentforge().current_dir(root).args(args).output().unwrap();
    let listed = run(&["list-files", "Snapshots", "skip.cs", "keep.cs"]);
    assert!(listed.status.success());
    assert_eq!(listed.stdout, b"keep.cs\n");
    assert_eq!(run(&["skip.cs"]).stdout, source);
    fs::write(root.join("skip.cs"), [0xff]).unwrap();
    for mode in ["list-files", "check", "diff", "format"] {
        let out = run(&[mode, "Snapshots", "skip.cs"]);
        assert!(out.status.success(), "{mode}: {out:?}");
        assert!(out.stdout.is_empty());
    }
    assert_eq!(fs::read(root.join("Snapshots/Test.cs")).unwrap(), source);
    assert_eq!(fs::read(root.join("skip.cs")).unwrap(), [0xff]);
}

#[test]
fn parent_paths_use_the_rules_of_their_real_directory() {
    let dir = tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    fs::write(a.join(".indentforgeignore"), "*.cs\n").unwrap();
    fs::write(a.join(".editorconfig"), "root=true\n[*]\nindent_size=8\n").unwrap();
    fs::write(b.join(".editorconfig"), "root=true\n[*]\nindent_size=2\n").unwrap();
    fs::write(b.join("B.cs"), "class B{int x;}").unwrap();
    let output = indentforge()
        .current_dir(&a)
        .args(["format", "../b/B.cs"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = fs::read_to_string(b.join("B.cs")).unwrap();
    assert_eq!(text, "class B\n{\n  int x;\n}\n");
}

#[test]
fn cli_ci_contract() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join(".indentforgeignore"), "skip.cs\n").unwrap();
    for file in ["skip.cs", "Auto.g.cs", "ok.cs"] {
        fs::write(root.join(file), "class C{int x;}").unwrap();
    }
    let run = |mode| {
        indentforge()
            .current_dir(root)
            .args([mode, "."])
            .output()
            .unwrap()
    };
    let checked = run("--check");
    assert_eq!(checked.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(checked.stdout).unwrap().lines().count(),
        1
    );
    assert!(
        String::from_utf8(run("--diff").stdout)
            .unwrap()
            .contains("+class C")
    );
    assert_eq!(
        fs::read_to_string(root.join("ok.cs")).unwrap(),
        "class C{int x;}"
    );
    assert!(run("--write").status.success());
    assert!(run("--check").status.success());
    assert_eq!(
        fs::read_to_string(root.join("skip.cs")).unwrap(),
        "class C{int x;}"
    );
}

#[test]
fn editorconfig_csharp_spacing() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join(".editorconfig"),
        "root = true
[*.cs]
csharp_space_before_comma = true
csharp_space_after_cast = true
csharp_space_between_method_call_name_and_opening_parenthesis = true
csharp_space_between_method_declaration_name_and_open_parenthesis = true
csharp_space_between_method_call_parameter_list_parentheses = true
csharp_space_between_method_declaration_parameter_list_parentheses = true
csharp_space_between_square_brackets = true
csharp_new_line_before_catch = false
csharp_new_line_before_finally = false
",
    )
    .unwrap();
    let output = format(
        &dir.path().join("Demo.cs"),
        "class C{void Go(int n){try{F((int)x,a[n]);} catch{} finally{}}}",
        None,
    )
    .unwrap();
    for token in [
        "Go ( int n )",
        "F ( (int) x , a[ n ] )",
        "} catch",
        "} finally",
    ] {
        assert!(output.contains(token), "{output}");
    }
}

#[test]
fn cli_commands() {
    let dir = tempdir().unwrap();
    let run = |args: &[&str]| {
        indentforge()
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    let config = dir.path().join(".editorconfig");
    assert!(run(&["init"]).status.success());
    fs::write(&config, "root=true\n[*.cs]\nmax_line_length=62\n").unwrap();
    assert_eq!(run(&["init"]).status.code(), Some(2));
    let options = run(&["print-config", "Test.cs"]);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&options.stdout).unwrap()["options"]["width"],
        62
    );
    let path = dir.path().join("Test.cs");
    fs::write(&path, "class C{int x;}").unwrap();
    assert!(run(&["list-files"]).stdout.ends_with(b"Test.cs\n"));
    let quiet = run(&["check", "--quiet"]);
    assert!(quiet.stdout.is_empty());
    assert_eq!(quiet.status.code(), Some(1));
    assert_eq!(run(&["fmt", "--check", "."]).status.code(), Some(1));
    assert_eq!(run(&["diff"]).status.code(), Some(1));
    assert_eq!(fs::read_to_string(&path).unwrap(), "class C{int x;}");
    assert!(run(&["format", "."]).status.success());
    assert!(run(&["check"]).status.success());
    assert!(!run(&["completions", "bash"]).stdout.is_empty());
    assert_eq!(run(&["version"]).stdout, run(&["--version"]).stdout);
}

#[test]
fn editorconfig_values() {
    let dir = tempdir().unwrap();
    let format = |name: &str, settings: &str, src: &str| {
        fs::write(
            dir.path().join(".editorconfig"),
            format!("root = true\n[*]\n{settings}\n"),
        )
        .unwrap();
        let path = dir.path().join(name);
        fs::write(&path, src).unwrap();
        let output = indentforge()
            .args(["format", "--no-cache"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{settings}: {output:?}");
        fs::read_to_string(path).unwrap()
    };
    let class = "class C : B { int P { get { return 1; } } void M() { if (a) { F(); } } }";
    // Lists, the older severity suffix and comments after a value.
    for value in ["methods,properties", "properties , methods:silent # why"] {
        assert_eq!(
            format(
                "a.cs",
                &format!("csharp_new_line_before_open_brace = {value}"),
                class
            ),
            "class C : B {\n    int P\n    {\n        get {\n            return 1;\n        }\n    }\n\n    \
             void M()\n    {\n        if (a) {\n            F();\n        }\n    }\n}\n"
        );
    }
    format("a.cs", "max_line_length = 120 # wide screens", class);
    // The same results as `dotnet format`.
    let body = "for (int i = 0; i < 3; i++) F(G(), (int)(a + b[0]), new int[1, 2], new int[] { });";
    for (setting, expected) in [
        (
            "zz = 1",
            "for (int i = 0; i < 3; i++)\n    F(G(), (int)(a + b[0]), new int[1, 2], new int[] { });\n",
        ),
        (
            "csharp_space_between_parentheses = control_flow_statements, type_casts",
            "for ( int i = 0; i < 3; i++ )\n    F(G(), ( int )(a + b[0]), new int[1, 2], new int[] { });\n",
        ),
        (
            "csharp_space_between_parentheses = expressions",
            "for (int i = 0; i < 3; i++)\n    F(G(), (int)( a + b[0] ), new int[1, 2], new int[] { });\n",
        ),
        (
            "csharp_space_before_semicolon_in_for_statement = true\ncsharp_space_after_semicolon_in_for_statement = false",
            "for (int i = 0 ;i < 3 ;i++)\n    F(G(), (int)(a + b[0]), new int[1, 2], new int[] { });\n",
        ),
        (
            "csharp_space_before_open_square_brackets = true\ncsharp_space_between_empty_square_brackets = true",
            "for (int i = 0; i < 3; i++)\n    F(G(), (int)(a + b [0]), new int [1, 2], new int [ ] { });\n",
        ),
        (
            "csharp_space_between_method_call_empty_parameter_list_parentheses = true",
            "for (int i = 0; i < 3; i++)\n    F(G( ), (int)(a + b[0]), new int[1, 2], new int[] { });\n",
        ),
        (
            "csharp_space_around_binary_operators = none",
            "for (int i = 0; i<3; i++)\n    F(G(), (int)(a+b[0]), new int[1, 2], new int[] { });\n",
        ),
    ] {
        assert_eq!(format("a.cs", setting, body), expected, "{setting}");
    }
    assert_eq!(
        format(
            "a.cs",
            "csharp_space_before_colon_in_inheritance_clause = false\ncsharp_space_between_method_declaration_empty_parameter_list_parentheses = true",
            "class C : B { C() : base() { } }"
        ),
        "class C: B\n{\n    C( ) : base()\n    {\n    }\n}\n"
    );
    // A space would end an implicit Razor expression.
    let spaces = "csharp_space_before_dot = true\ncsharp_space_before_open_square_brackets = true\ncsharp_space_between_method_call_name_and_opening_parenthesis = true";
    assert_eq!(
        format("a.razor", spaces, "<p>@a.B(1)[0].C</p>\n<p>@(a.B(1))</p>"),
        "<p>@a.B(1)[0].C</p>\n<p>@(a .B (1))</p>\n"
    );
    let blocks = "@try { <p>x</p> } catch (Exception e) { <p>y</p> } finally { <p>z</p> }";
    assert_eq!(
        format("a.razor", "csharp_new_line_before_catch = false", blocks),
        "@try\n{\n    <p>x</p>\n} catch (Exception e)\n{\n    <p>y</p>\n}\nfinally\n{\n    <p>z</p>\n}\n"
    );
    let switch = "@switch (x)\n{\ncase 1:\n<p>a</p>\nbreak;\ncase 2:\n{ <p>b</p> }\nbreak;\n}";
    assert_eq!(
        format(
            "a.razor",
            "csharp_indent_switch_labels = false\ncsharp_indent_case_contents_when_block = false",
            switch
        ),
        "@switch (x)\n{\ncase 1:\n    <p>a</p>\n    break;\ncase 2:\n{\n    <p>b</p>\n}\nbreak;\n}\n"
    );
    assert_eq!(
        format("a.razor", "", switch),
        "@switch (x)\n{\n    case 1:\n        <p>a</p>\n        break;\n    case 2:\n        {\n            <p>b</p>\n        }\n        break;\n}\n"
    );
    // The comment is gone before `tab` is replaced by `tab_width`.
    assert_eq!(
        format(
            "a.cs",
            "indent_size = tab # why\ntab_width = 2",
            "class C { int x; }"
        ),
        "class C\n{\n  int x;\n}\n"
    );
    for (setting, src, expected) in [
        (
            "csharp_space_before_open_square_brackets = true\ncsharp_space_between_empty_square_brackets = true",
            "int[] a = new[] { 1 }; var b = a?[0] is [];",
            "int [ ] a = new [ ] { 1 };\nvar b = a? [0] is [ ];\n",
        ),
        (
            "csharp_space_before_comma = true",
            "int[,] a = new int[1, 2];",
            "int[,] a = new int[1 , 2];\n",
        ),
        (
            "csharp_space_before_semicolon_in_for_statement = true",
            "for (; x < 3;) F();",
            "for (; x < 3 ;)\n    F();\n",
        ),
        (
            "dotnet_style_operator_placement_when_wrapping = end_of_line",
            "var ok = first // why\n&& second;",
            "var ok = first // why\n    &&\n    second;\n",
        ),
        (
            "csharp_indent_labels = flush_left\nmax_line_length = 30",
            "Run(firstArgument, x => { retry: goto retry; });",
            "Run(firstArgument, x =>\n{\nretry:\n    goto retry;\n});\n",
        ),
        (
            "csharp_space_after_keywords_in_control_flow_statements = false\ncsharp_space_between_parentheses = expressions",
            "var a = p is (A() or B()) ? 1 : when();",
            "var a = p is ( A() or B() ) ? 1 : when();\n",
        ),
    ] {
        assert_eq!(format("a.cs", setting, src), expected, "{setting}");
    }
    // `!` and `==` would become `!=` and `=`.
    assert_eq!(
        format(
            "a.cs",
            "csharp_space_around_binary_operators = none",
            "var x = a! == b;"
        ),
        "var x = a! ==b;\n"
    );
    assert_eq!(
        format("a.ts", "quote_type = single", "f(\"a\", \"it's\")"),
        "f('a', \"it's\");\n"
    );
}

#[test]
fn css_comments_stay_in_their_value() {
    let dir = tempdir().unwrap();
    for name in ["a.css", "a.scss"] {
        let path = dir.path().join(name);
        fs::write(
            &path,
            "a{left:0/*rtl:ignore*/;color:red/* one *//* two */}\nb{color:red;/* own */top:0!important/* c */;--x:/* d */;content:\"/* s */\"}\nc{color:red\n/* own */}",
        )
        .unwrap();
        let output = indentforge()
            .args(["format", "--no-cache"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "a {\n  left: 0 /*rtl:ignore*/;\n  color: red /* one */ /* two */;\n}\nb {\n  color: red; /* own */\n  \
             top: 0 /* c */ !important;\n  --x: ; /* d */\n  content: \"/* s */\";\n}\nc {\n  color: red;\n  /* own */\n}\n"
        );
    }
}

#[test]
fn css_that_only_looks_unusual() {
    let dir = tempdir().unwrap();
    for (name, expected) in [
        (
            "a.css",
            "@container style((--r: 16/9)) {\n  a {\n    width: calc(1px - (var(--z)));\n  }\n}\nb {\n  \
             b: my-url(/* ( */ 1px);\n  c: d /* e */;\n  /* own */\n}\nc {\n  width: min(var(--é), 1px);\n  content: \"\u{e000}\u{e001}(\";\n  \
             c: d /* e\n  f */;\n  g: h;\n}\n",
        ),
        (
            "b.css",
            "/* clamp(min, val, max; see spec) */\n.box {\n  width: calc((var(--x, {a}) + 1px) / 2);\n}\n\
             @media screen {\n  a {\n    content: \"calc(\";\n  }\n}\n",
        ),
        ("c.css", "@import \"calc(.css\";\n/* malva-ignore-file */\n"),
        (
            "b.scss",
            "@mixin foo {\n  // calc(\n  a {\n    color: red;\n  }\n}\n",
        ),
        (
            "a.scss",
            "$x: \"hello #{\"(\"} #{\"/*\"} world\";\n$y: a, b /* c */ !default;\n\
             $m: map.get((\"a\": var(--x), \"b\": 2), \"a\");\na {\n  left: 0 /*rtl:ignore*/;\n  \
             top: #{$x} /* c */;\n  right: 0 /* c */ // d\n    !important;\n  @include foo(#{$x}); /* c */\n  font: {\n    family: x /* d */;\n  }\n  \
             width: calc(1px - (#{$x} * 2));\n}\n",
        ),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, expected).unwrap();
        let output = indentforge()
            .args(["format", "--no-cache"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }
}

#[test]
fn unfinished_scss_is_an_error() {
    let dir = tempdir().unwrap();
    // The parser would never return for the first five, and it crashes on the last.
    for src in [
        "a { width: calc(1px - // ) }",
        "a { width: calc(1px - $x { }",
        "--x: calc(1px",
        "a { width: c\\61 lc(1px",
        "a { width: calc(#{min(1px /* x",
        "color: red * ",
    ] {
        fs::write(dir.path().join("a.scss"), src).unwrap();
        fs::write(dir.path().join("b.css"), "a{background:url(//x.y/(z)}").unwrap();
        fs::write(dir.path().join("c.css"), "a{background:url(//x.y/z)}").unwrap();
        let output = indentforge()
            .args(["format", "--no-cache"])
            .arg(dir.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{src}");
        assert_eq!(fs::read_to_string(dir.path().join("a.scss")).unwrap(), src);
        assert_eq!(
            fs::read_to_string(dir.path().join("c.css")).unwrap(),
            "a {\n  background: url(//x.y/z);\n}\n"
        );
    }
}

#[test]
fn css_math_in_any_function() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.css");
    let expected = "a {\n  --x: ★(1);\n  background: url(//a.b/c.png);\n  left: calc(1px - (VAR(--x)));\n  \
                    top: round(nearest, 1px - (var(--x)), 1px);\n  right: calc(1px - (var(--x, url(//a.png))));\n}\n";
    fs::write(&path, expected.replace(['\n', ' '], " ")).unwrap();
    let output = indentforge()
        .args(["format", "--no-cache"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read_to_string(path).unwrap(), expected);
}

#[test]
fn css_math_keeps_parentheses_around_variables() {
    let dir = tempdir().unwrap();
    for name in ["a.css", "a.scss"] {
        let path = dir.path().join(name);
        fs::write(
            &path,
            "/* it's ( é */\na{width:calc(1px - (var(--x)));top:calc(2*(3*4px) - (var(--y)/2));content:\"calc((var(--x)))\"}",
        )
        .unwrap();
        let output = indentforge()
            .args(["format", "--no-cache"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "/* it's ( é */\na {\n  width: calc(1px - (var(--x)));\n  top: calc(2 * 3 * 4px - (var(--y) / 2));\n  content: \"calc((var(--x)))\";\n}\n"
        );
    }
}

#[test]
fn dotnet_web_project_scope() {
    for name in [
        "App.jsx",
        "App.tsx",
        "Main.xaml",
        "Main.axaml",
        "App.fsproj",
        "App.vbproj",
        "Legacy.sln",
    ] {
        assert!(
            !indentforge::supported(std::path::Path::new(name)),
            "{name}"
        );
    }
    for name in [
        "Example.slnf",
        "manifest.webmanifest",
        "dotnet-tools.json",
        "global.json",
        "launchSettings.json",
        "appsettings.Development.json",
    ] {
        assert_eq!(stable(name, r#"{"key":1}"#), "{ \"key\": 1 }\n");
    }
    assert!(stable("appsettings.json", "{\n// example\n\"key\":1}").contains("// example"));
    for name in [
        "Directory.Build.props",
        "Directory.Build.targets",
        "Directory.Packages.props",
        "NuGet.Config",
        "Web.config",
        "Test.runsettings",
        "Project.slnx",
        "docker-compose.dcproj",
        "Analysis.ruleset",
        "Deploy.pubxml",
    ] {
        assert_eq!(
            stable(name, "<Project><X/></Project>"),
            "<Project>\n  <X />\n</Project>\n"
        );
    }
    assert_eq!(
        stable("Grid.razor.js", "const id=x=>x"),
        "const id = (x) => x;\n"
    );
    assert_eq!(
        stable("Grid.razor.css", "a{color:red}"),
        "a {\n  color: red;\n}\n"
    );
}

#[test]
fn yaml_preserves_workflows_and_compose_values() {
    let ci = stable(
        "ci.yml",
        "on: [push,pull_request]\njobs:\n    build:\n        steps:\n          - run: |\n              dotnet build\n              echo \"${{ github.ref }}\"  \n",
    );
    assert_eq!(
        ci,
        "on: [push, pull_request]\njobs:\n  build:\n    steps:\n      - run: |\n          dotnet build\n          echo \"${{ github.ref }}\"  \n"
    );
    let compose = stable(
        "compose.yaml",
        "x-base: &base\n    restart:   always\nservices:\n    api:\n        <<: *base\n        image:   \"api:${TAG:-latest}\" # app\n",
    );
    assert_eq!(
        compose,
        "x-base: &base\n  restart: always\nservices:\n  api:\n    <<: *base\n    image: \"api:${TAG:-latest}\" # app\n"
    );
    for script in [
        "run: |\n  echo hi",
        "run: |+\n  echo hi\n\n\n",
        "run: >-\n  dotnet\n  test\n",
        "run: |\n  a\n     \n\n  b\n   \nc: 1\n",
        "run: >\n  a\n     \n  b\n",
    ] {
        assert_eq!(stable("ci.yaml", script), script);
    }
    assert_eq!(
        stable(
            "ci.yml",
            "a:\n    - |\n        b\n          \n     \n        c\n"
        ),
        "a:\n  - |\n    b\n      \n\n    c\n"
    );
    // An empty block, and a header on a line of its own.
    for (script, expected) in [
        (
            "a:\n  x: |\n  \nb: |+\n  z\n\n",
            "a:\n  x: |\n\nb: |+\n  z\n\n",
        ),
        (
            "a: &c\n  |\n    x\n   \n    y\nb: |+\n  z\n\n",
            "a: &c |\n  x\n\n  y\nb: |+\n  z\n\n",
        ),
        (
            "a: &c\n  |\n    x\n   \n      \n    y\n",
            "a: &c |\n  x\n\n    \n  y\n",
        ),
        (
            "a: !<tag:yaml.org,2002:str>\n  |\n    x\n    \n      \n    y\n",
            "a: !<tag:yaml.org,2002:str> |\n  x\n\n    \n  y\n",
        ),
        ("run: |+\n  a\n\t\n", "run: |+\n  a\n"),
    ] {
        assert_eq!(stable("ci.yml", script), expected);
    }
    // Spaces after the last line break belong to the value only if they are deeper than the text.
    for (script, expected) in [
        ("run: |\n  a\n ", "run: |\n  a\n"),
        ("run: |\n  a\n    ", "run: |\n  a\n    "),
        ("run: |\n  a  ", "run: |\n  a  "),
        ("run: a\n  ", "run: a\n"),
    ] {
        assert_eq!(stable("ci.yml", script), expected);
    }
    assert_eq!(
        stable("both.yml", "---\nx:   yes\n---\nx:   'no'"),
        "---\nx: yes\n---\nx: \"no\"\n"
    );
}

#[test]
fn yaml_discovery_settings_and_no_overwrite() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let workflow = root.join(".github/workflows");
    fs::create_dir_all(&workflow).unwrap();
    fs::write(
        root.join(".editorconfig"),
        "root=true\n[*.yml]\nindent_style=tab\nindent_size=4\nend_of_line=crlf\n",
    )
    .unwrap();
    fs::write(root.join(".indentforgeignore"), "ignored.yml\n").unwrap();
    for file in [
        ".github/workflows/build.yml",
        ".github/workflows/ignored.yml",
        ".private.yml",
        ".gitlab-ci.yml",
    ] {
        fs::write(root.join(file), "jobs:\n  build:   true").unwrap();
    }
    let run = || {
        indentforge()
            .current_dir(root)
            .args(["format", "."])
            .output()
            .unwrap()
    };
    assert!(run().status.success());
    for name in [".github/workflows/build.yml", ".gitlab-ci.yml"] {
        assert_eq!(
            fs::read_to_string(root.join(name)).unwrap(),
            "jobs:\r\n    build: true\r\n"
        );
    }
    for name in [".github/workflows/ignored.yml", ".private.yml"] {
        assert_eq!(
            fs::read_to_string(root.join(name)).unwrap(),
            "jobs:\n  build:   true"
        );
    }
    let broken = root.join("broken.yaml");
    fs::write(&broken, "key: [broken").unwrap();
    assert_eq!(run().status.code(), Some(2));
    assert_eq!(fs::read_to_string(broken).unwrap(), "key: [broken");
}

#[test]
fn layout_presets_work_in_both_languages() {
    for (preset, expected) in [
        ("openai", "\n{\n    void Go()"),
        ("anthropic", "\r\n{\r\n    void Go()"),
        ("aws-lambda", "\r\n{\r\n    void Go()"),
        ("unity-graphics", "\n{\n    void Go()"),
        ("jetbrains-fsharp", "\n{\n  void Go()"),
        ("maui", "\n{\n\tvoid Go()"),
        (
            "google",
            " {\n  void Go() {\n    if (ok) {\n      Run();\n    } else {",
        ),
        (
            "microsoft",
            "\n{\n    void Go()\n    {\n        if (ok)\n        {\n            Run();\n        }\n        else\n        {",
        ),
    ] {
        let dir = tempdir().unwrap();
        let init = || {
            indentforge()
                .current_dir(dir.path())
                .args(["init", "--preset", preset])
                .output()
                .unwrap()
        };
        assert!(init().status.success());
        assert!(!init().status.success());
        for (path, head) in [("A.cs", "class A"), ("A.razor", "@code")] {
            let code = format!("{head}{{void Go(){{if(ok){{Run();}}else{{Stop();}}}}}}");
            let out = format(&dir.path().join(path), &code, None).unwrap();
            assert!(out.starts_with(&format!("{head}{expected}")), "{out}");
        }
    }
}

#[test]
fn sort_named_bindings_without_reordering_modules() {
    let dir = tempdir().unwrap();
    let code = "import { z, a } from \"z\";\nimport \"setup\";\nimport { d, b } from \"a\";\nexport { z, a };\n";
    assert_eq!(stable("main.js", code), code);
    fs::write(
        dir.path().join(".editorconfig"),
        "root=true\n[*.{ts,js}]\nindentforge_sort_named_imports_exports=true\n",
    )
    .unwrap();
    for file in ["main.ts", "main.js"] {
        let result = format(&dir.path().join(file), code, None).unwrap();
        assert_eq!(
            result,
            "import { a, z } from \"z\";\nimport \"setup\";\nimport { b, d } from \"a\";\nexport { a, z };\n"
        );
    }
}

#[test]
fn sort_imports_like_oxfmt() {
    let dir = tempdir().unwrap();
    let config = "root=true\n[*]\nindentforge_sort_imports=true\n";
    fs::write(dir.path().join(".editorconfig"), config).unwrap();
    let sorted = |name: &str, code: &str| {
        let file = dir.path().join(name);
        let result = format(&file, code, None).unwrap();
        assert_eq!(format(&file, &result, None).unwrap(), result);
        result
    };
    // The expected text is the output of Oxfmt 0.85 with `"sortImports": true`.
    let code = "// header\n\nimport css from \"./a.css\";\n// about b\nimport { b } from \"../b\"; // why b\nimport \"setup\";\n// loose\n\nimport x10 from \"x10\";\nimport type { T } from \"@/types\";\nimport x9 from \"X9\";\nimport path from \"path\";\n// after\nrun();\nimport z from \"z\";\n// dprint-ignore\nimport   kept   from \"kept\";\nimport a from \"a\";\n";
    let expected = "// header\n\nimport path from \"path\";\n\nimport x9 from \"X9\";\nimport \"setup\";\n// loose\nimport x10 from \"x10\";\n\nimport type { T } from \"@/types\";\n\n// about b\nimport { b } from \"../b\"; // why b\n\nimport css from \"./a.css\";\n// after\nrun();\nimport z from \"z\";\n// dprint-ignore\nimport   kept   from \"kept\";\nimport a from \"a\";\n";
    assert_eq!(sorted("a.ts", code), expected);
    let page =
        "<script type=\"module\">\n    import b from \"b\";\n    import a from \"a\";\n</script>\n";
    assert!(sorted("a.razor", page).contains("\"a\";\n    import b"));
    // The order of names that stand for Razor says nothing.
    let page = page.replace("from \"b\"", "from \"@B\"");
    assert_eq!(sorted("a.razor", &page), page);
}

/// With a stand-in for the .NET SDK that writes down its input.
#[cfg(unix)]
#[test]
fn remove_unused_usings() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let dotnet = root.join("bin/dotnet");
    for folder in ["bin", "src/App/Sub", "src/Lib"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    let script = "#!/bin/sh\necho \"$PWD $3\" > \"$LOG\"\ncat >> \"$LOG\"\ntest -s \"$CustomBeforeMicrosoftCommonTargets\" && exit \"$RESULT\"\n";
    fs::write(&dotnet, script).unwrap();
    fs::set_permissions(&dotnet, fs::Permissions::from_mode(0o755)).unwrap();
    for (file, text) in [
        ("All.slnx", "<Solution />\n"),
        ("src/App/App.csproj", "<Project />\n"),
        ("src/App/Sub/A.cs", "using   System;\n"),
        ("src/App/If.cs", "using   System;\n# if DEBUG\n#endif\n"),
        ("src/App/Global.cs", "global  using System;\n"),
        ("src/App/Skipped.cs", "using   System;\n"),
        ("src/Lib/B.cs", "using   System;\n"),
        (".indentforgeignore", "Skipped.cs\n"),
    ] {
        fs::write(root.join(file), text).unwrap();
    }
    let log = root.join("log");
    let run = |args: &[&str], result: &str| {
        let path = std::env::var("PATH").unwrap();
        let output = indentforge()
            .arg("format")
            .args(args)
            .current_dir(&root)
            .env("PATH", format!("{}:{path}", root.join("bin").display()))
            .env("LOG", &log)
            .env("RESULT", result)
            .output()
            .unwrap();
        (
            output.status.code(),
            fs::read_to_string(&log).unwrap_or_default(),
        )
    };
    let root = root.display();
    let failed = run(&["--remove-unused-usings", "src"], "1");
    assert_eq!(failed.0, Some(2));
    let source = || fs::read_to_string(format!("{root}/src/App/Sub/A.cs")).unwrap();
    assert_eq!(source(), "using   System;\n");
    let expected = format!("{root} {root}/All.slnx\nsrc/App/Sub/A.cs\nsrc/Lib/B.cs\n");
    assert_eq!(
        run(&["--remove-unused-usings", "src"], "0"),
        (Some(0), expected)
    );
    assert_eq!(source(), "using System;\n");
    // The nearest project is enough, and it loads faster than the solution.
    let expected = format!("{root}/src/App {root}/src/App/App.csproj\nSub/A.cs\n");
    assert_eq!(
        run(&["--remove-unused-usings", "src/App"], "0"),
        (Some(0), expected)
    );
    let lib = format!("{root} {root}/All.slnx\nsrc/Lib/B.cs\n");
    let choice = "--remove-unused-usings=All.slnx";
    assert_eq!(run(&[choice, "src/Lib"], "0"), (Some(0), lib));
    // The setting does the same for its files, but not for --write or check.
    let config = "root=true\n[*]\nindentforge_remove_unused_usings=true\n";
    fs::write(format!("{root}/src/App/.editorconfig"), config).unwrap();
    let expected = format!("{root}/src/App {root}/src/App/App.csproj\nSub/A.cs\n");
    assert_eq!(run(&["src"], "0"), (Some(0), expected));
    fs::write(format!("{root}/Other.sln"), "").unwrap();
    assert_eq!(run(&["--remove-unused-usings", "src/Lib"], "0").0, Some(2));
    fs::remove_file(&log).unwrap();
    assert_eq!(run(&["src", "--check"], "0"), (Some(0), String::new()));
    let write = indentforge()
        .args(["--write", "src"])
        .current_dir(dir.path())
        .status();
    assert!(write.unwrap().success() && !log.exists());
    fs::remove_file(format!("{root}/src/App/.editorconfig")).unwrap();
    assert_eq!(run(&["src"], "0"), (Some(0), String::new()));
}

#[test]
fn sort_razor_usings() {
    let dir = tempdir().unwrap();
    let config = dir.path().join(".editorconfig");
    let sorted = |extra: &str, code: &str| {
        fs::write(&config, format!("root=true\n[*]\n{extra}")).unwrap();
        let file = dir.path().join("a.razor");
        let result = format(&file, code, None).unwrap();
        assert_eq!(format(&file, &result, None).unwrap(), result);
        result
    };
    let code = "@page \"/a\"\n@using Zeta\n@using System.Linq;\n@using App\n\n@using static System.Math\n@using J = System.Text.Json\n@inject Foo Foo\n@using C\n@* heading *@\n@using B\n@using A\n\n<p>a</p>\n";
    let expected = "@page \"/a\"\n@using System.Linq;\n@using App\n@using Zeta\n@using static System.Math\n@using J = System.Text.Json\n@inject Foo Foo\n@using C\n@* heading *@\n@using A\n@using B\n\n<p>a</p>\n";
    assert_eq!(sorted("", code), expected);
    assert_eq!(sorted("indentforge_sort_usings=false", code), code);
    let grouped = sorted("dotnet_separate_import_directive_groups=true", code);
    assert!(grouped.contains("Linq;\n\n@using App\n\n@using Zeta\n\n@using static"));
    let ignored = "@* indentforge-ignore-start *@\n@using C\n@using A\n@* indentforge-ignore-end *@\n<p>a</p>\n";
    assert_eq!(sorted("", ignored), ignored);
    // The C# in a page with markup in it follows the same rules.
    let code = "@code\n{\n    static public int C;\n    RenderFragment F => @<p>@C</p>;\n    enum E { A, B }\n}\n";
    let expected = "@code\n{\n    public static int C;\n\n    RenderFragment F => @<p>@C</p>;\n\n    enum E\n    {\n        A,\n        B,\n    }\n}\n";
    assert_eq!(sorted("", code), expected);
    let off = "indentforge_sort_modifiers=false\nindentforge_trailing_commas=false\n";
    let result = sorted(off, code);
    assert!(result.contains("static public int C;") && result.contains("        B\n"));
}

#[test]
fn csharp_in_razor_directives() {
    for (code, expected) in [
        (
            "@inject   IMap<string,int>   Map",
            "@inject IMap<string, int> Map",
        ),
        (
            "@attribute [ Authorize( Roles=\"a,  b\",Policy=X ) ]",
            "@attribute [Authorize(Roles = \"a,  b\", Policy = X)]",
        ),
        ("@attribute [A(new[]{1,})]", "@attribute [A(new[] { 1, })]"),
        (
            "@typeparam T   where T:class,new()",
            "@typeparam T where T : class, new()",
        ),
        ("@typeparam TItem", "@typeparam TItem"),
        ("@inherits  Base<int,string>", "@inherits Base<int, string>"),
        ("@implements  I<A,B>", "@implements I<A, B>"),
        ("@page  \"/a/{Id:int}\"", "@page \"/a/{Id:int}\""),
    ] {
        let page = |line: &str| format!("{line}\n<p>a</p>\n");
        assert_eq!(stable("Page.razor", &page(code)), page(expected));
    }
    assert_eq!(
        stable("Page.cshtml", "@model  Page<A,B>\n<p>a</p>\n"),
        "@model Page<A, B>\n<p>a</p>\n"
    );
}

#[test]
fn sort_usings() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("a.cs");
    let sorted = |extra: &str, code: &str| {
        let config = format!("root=true\n[*.cs]\n{extra}");
        fs::write(dir.path().join(".editorconfig"), config).unwrap();
        let result = format(&file, code, None).unwrap();
        assert_eq!(format(&file, &result, None).unwrap(), result);
        result
    };
    let code = "\
// License

extern alias old;
global using Xunit;
using Zeta;
using static System.Math; // Pi
using app.Models;

// For the lists.
using System.Collections.Generic;
using Json = System.Text.Json;
using System;
using App;
using global::System.Linq;

namespace A
{
    using C;
    using B;

    class D
    {
    }
}
";
    let expected = "\
// License

extern alias old;
global using Xunit;
using System;
// For the lists.
using System.Collections.Generic;
using app.Models;
using App;
using global::System.Linq;
using Zeta;
using static System.Math; // Pi
using Json = System.Text.Json;

namespace A
{
    using B;
    using C;

    class D
    {
    }
}
";
    assert_eq!(sorted("", code), expected);
    let grouped = sorted("dotnet_separate_import_directive_groups=true\n", code);
    assert!(grouped.contains("old;\n\nglobal using Xunit;\n\nusing System;\n// For"));
    assert!(
        grouped.contains("Generic;\n\nusing app.Models;\n\nusing App;\n\nusing global::System.Linq;\n\nusing Zeta;\n\nusing static")
    );
    let mixed = sorted("dotnet_sort_system_directives_first=false\n", code);
    assert!(
        mixed
            .contains("using app.Models;\nusing App;\nusing global::System.Linq;\nusing System;\n")
    );
    assert_eq!(
        sorted("", "namespace A;\n\nusing C;\n\nusing B;\n"),
        "namespace A;\n\nusing B;\nusing C;\n"
    );
    for (code, expected) in [
        // Two comments on one line stay together.
        (
            "using C;\n/* a */ // b\nusing B;\nusing A;\n",
            "using A;\n/* a */ // b\nusing B;\nusing C;\n",
        ),
        // The blank line before the code does not depend on the comment.
        (
            "using C;\nusing B; // b\nFoo();\n",
            "using B; // b\nusing C;\n\nFoo();\n",
        ),
        (
            "namespace A; // a\n\nusing C;\nusing B;\n",
            "namespace A; // a\n\nusing B;\nusing C;\n",
        ),
        (
            "using B;\nusing A;\n\n// indentforge-ignore\nclass C { int x; }\n",
            "using A;\nusing B;\n\n// indentforge-ignore\nclass C { int x; }\n",
        ),
        (
            "using System /* a = b */;\nusing @Zeta;\nusing A1;\nusing A_b;\nusing App;\nusing app;\n",
            "using System /* a = b */;\nusing A_b;\nusing A1;\nusing app;\nusing App;\nusing @Zeta;\n",
        ),
        (
            "using\n/// b\nstatic B;\nusing A;\n",
            "using A;\nusing\n/// b\nstatic B;\n",
        ),
        (
            "using @static;\nusing B;\nusing static A;\n",
            "using B;\nusing @static;\nusing static A;\n",
        ),
        (
            "// indentforge-ignore\nFoo( 1 );\n\nnamespace A;\n\nusing C;\nusing B;\n",
            "// indentforge-ignore\nFoo( 1 );\n\nnamespace A;\n\nusing B;\nusing C;\n",
        ),
        (
            "extern alias System;\nextern alias A;\n",
            "extern alias A;\nextern alias System;\n",
        ),
    ] {
        assert_eq!(sorted("", code), expected);
    }
    assert_eq!(
        sorted(
            "csharp_space_before_dot=true\ndotnet_separate_import_directive_groups=true\n",
            "using System.Linq;\nusing App;\nusing System;\n"
        ),
        "using System;\nusing System .Linq;\n\nusing App;\n"
    );
    assert_eq!(
        sorted(
            "dotnet_separate_import_directive_groups=true\n",
            "using B;\nusing A.B;\nglobal using A;\n"
        ),
        "global using A;\nusing A.B;\n\nusing B;\n"
    );

    // These stay where they are.
    for code in [
        "using B;\n/* a */ /* b */\n\nusing A;\n",
        "using Z;\n#if DEBUG\nusing X;\n#endif\nusing A;\n\nclass C\n{\n    #if OTHER\n    {\n#endif\n}\n",
        "// indentforge-ignore\nnamespace A\n{\n    using C;\n    using B;\n}\n",
        "// indentforge-ignore-start\nusing D;\n#pragma warning disable\nusing C;\nusing B;\n// indentforge-ignore-end\n",
        "using B;\n#if DEBUG\nusing A;\n#endif\nusing A2;\n",
        "using B;\n\n// Heading\n\nusing A;\n",
        "using B;\n// indentforge-ignore\nusing A;\n",
        "using B;\n\nusing var file = Open();\nusing A a = new();\n",
    ] {
        assert_eq!(sorted("", code), code);
    }
    let off = "using B;\n\nusing A;\n";
    assert_eq!(sorted("indentforge_sort_usings=false\n", off), off);
}

#[test]
fn large_project_regressions() {
    let declarations = stable("App.cs", "class App{enum Mode{A};class Inner{};};");
    assert_eq!(declarations.matches("};").count(), 3);
    let code = stable(
        "Button.cs",
        "class Button{bool Test(){return ButtonGroup!=null&&ButtonGroup.FullWidth&&ButtonGroup.NoOtherButtonIsStretched();}}",
    );
    assert!(
        code.contains("ButtonGroup != null\n            &&"),
        "{code}"
    );
    assert_eq!(
        stable(
            "Alert.razor",
            "<main><div>\n   @ChildContent\n </div></main>"
        ),
        "<main>\n    <div>\n        @ChildContent\n    </div>\n</main>\n"
    );
    stable(
        "Page.cshtml",
        "<style>\n    /* first\n        second */\n    p{color:red}\n</style>",
    );
}

#[test]
fn mixed_razor_keeps_literals_and_formats_recoverable_regions() {
    let source = r#"@using Example;
<div><Widget @onclick=@(() => Save("a  b")) Value=1/></div>
@code { void Save(string value){ Log(value); } }"#;
    let out = stable("Page.razor", source);
    assert!(out.contains(r#"@onclick=@(() => Save("a  b"))"#), "{out}");
    assert!(
        out.contains("    <Widget") && out.contains("        Log(value);"),
        "{out}"
    );
    let out = stable(
        "List.cshtml",
        "@model (int Id, string Name)\n<div><p>@Model.Name</p></div>",
    );
    assert!(out.contains("\n    <p>@Model.Name</p>"));
    let fragment = r#"@code { RenderFragment Body => @<div>It's @Name</div>; }"#;
    let out = stable(
        "Card.razor",
        &format!("@using Foo;\n<div><p>Text</p></div>\n{fragment}"),
    );
    let formatted = "@code\n{\n    RenderFragment Body => @<div>It's @Name</div>;\n}";
    assert!(
        out.contains(formatted) && out.contains("\n    <p>Text</p>"),
        "{out}"
    );
    for input in [
        "@using Foo;\n<div></p>",
        "@{ <span> }\n</span>",
        "@code { void Bad( }",
    ] {
        assert!(
            format("Page.razor".as_ref(), input, None).is_err(),
            "{input}"
        );
    }
}

#[test]
fn markup_inside_csharp() {
    // As a value, with attributes that wrap.
    assert_eq!(
        stable(
            "Rows.razor",
            r#"@code{
RenderFragment<Item> Row=item=>@<Row Class="a-rather-long-class-name" OnClick="@(()=>Select(item))" Selected="@(item==current)"><b>@item.Name</b></Row>;
int count=0;
}"#
        ),
        r#"@code
{
    RenderFragment<Item> Row = item => @<Row
        Class="a-rather-long-class-name"
        OnClick="@(() => Select(item))"
        Selected="@(item == current)">
        <b>@item.Name</b>
    </Row>;
    int count = 0;
}
"#
    );
    // As statements of a method.
    assert_eq!(
        stable(
            "Render.razor",
            "@code{\nvoid Render(RenderTreeBuilder __builder){var x=1;\n<p>@(x+1)</p>\n@if(x>1){<b>a</b>}else{<i>b</i>}\n}\n}"
        ),
        "@code\n{\n    void Render(RenderTreeBuilder __builder)\n    {\n        var x = 1;\n        <p>@(x + 1)</p>\n        @if (x > 1)\n        {\n            <b>a</b>\n        }\n        else\n        {\n            <i>b</i>\n        }\n    }\n}\n"
    );
    // Strings and comments that only look like markup stay as they are.
    let out = stable(
        "Text.razor",
        "@code{\nstring s=\"x => @<b>no</b>\"; // @<i>no</i>\nRenderFragment F=>@<p>@(1+2)</p>;\n}",
    );
    assert!(
        out.contains("string s = \"x => @<b>no</b>\"; // @<i>no</i>\n"),
        "{out}"
    );
    assert!(
        out.contains("RenderFragment F => @<p>@(1 + 2)</p>;"),
        "{out}"
    );
    // A name used for the placeholders falls back to keeping the block.
    let block = "@code{ int __t0=1; RenderFragment F=>@<p>x</p>; }";
    assert!(stable("Name.razor", block).contains("@<p>x</p>"));
}

#[test]
fn markup_that_stays_as_written() {
    let raw = "@<b>@(1+2)</b>";
    let code = |line: &str| {
        format!("@code\n{{\n    {line}\n    RenderFragment F => @<i>@(1+2)</i>;\n}}\n")
    };
    for line in [
        // Strings, also inside the holes of other strings.
        r#"string S() => $"a {(ok ? "@<b>@(1+2)</b>" : "}")}";"#,
        r#"string S() => $@"a ""{(ok ? "@<b>@(1+2)</b>" : "}")}";"#,
        r#"string S() => $$"""{"a": {{(ok ? "@<b>@(1+2)</b>" : "}")}}}""";"#,
        r#"string S() => @"""a"" @<b>@(1+2)</b>";"#,
        // Ignored code.
        "// indentforge-ignore\n    RenderFragment R =>  @<b>@(1+2)</b>;",
    ] {
        let out = stable("Kept.razor", &code(line));
        assert!(out.contains(line), "{out}");
        assert!(
            out.contains("RenderFragment F => @<i>@(1 + 2)</i>;"),
            "{out}"
        );
    }
    for text in [
        format!("@preservewhitespace true\n<p>@F(x=>{raw})</p>\n"),
        format!("@* indentforge-ignore *@\n<p>@F(x=>{raw})</p>\n"),
        format!("<script>\n    var a = @F(x=>{raw});\n</script>\n"),
        format!("<pre>@F(x=>{raw})</pre>\n"),
    ] {
        assert_eq!(stable("Kept.razor", &text), text);
    }
    // The apostrophe does not start a character here, nor does the file end too soon after one.
    let region = code("#region Don't").replace("}\n", "#endregion\nchar c='a';}");
    let out = stable("Region.razor", &region);
    assert!(out.contains("=> @<i>@(1 + 2)</i>;"), "{out}");
    stable("Head.razor", "@if(F(@<p>@(1+2)</p>)){<p>ok</p>}");
}

#[test]
fn inline_js_and_css() {
    // Razor stays as written, whatever it stands for.
    assert_eq!(
        stable(
            "Page.cshtml",
            r#"<script nonce="@Nonce">
const cart={id:@Model.Id,name:'@Model.Name',items:@Html.Raw(Json.Serialize(Model.Items)),n:@(x?1:2)};
@if(Model.IsOpen){
    <text>open(1);</text>
}
load("@Url.Action("Index","Home")",'__executed');
@Html.Raw(Model.Setup)
const text=`a
  ${cart.id}`;
</script>
<style>
a{color:@Color;width:@(W)px;height:@(H)%}
@@media (max-width:100px){#@Id{margin:0}}
</style>
<script type="application/ld+json">{"id":@Model.Id,"name":"@Model.Name"}</script>"#
        ),
        r#"<script nonce="@Nonce">
    const cart = {
        id: @Model.Id,
        name: '@Model.Name',
        items: @Html.Raw(Json.Serialize(Model.Items)),
        n: @(x?1:2)
    };
    @if(Model.IsOpen){
        <text>open(1);</text>
    }
    load("@Url.Action("Index","Home")", "__executed");
    @Html.Raw(Model.Setup)
    const text = `a
  ${cart.id}`;
</script>
<style>
    a {
        color: @Color;
        width: @(W)px;
        height: @(H)%;
    }
    @@media (max-width: 100px) {
        #@Id {
            margin: 0;
        }
    }
</style>
<script type="application/ld+json">
    { "id": @Model.Id, "name": "@Model.Name" }
</script>
"#
    );
    // Attributes.
    assert_eq!(
        stable(
            "Attributes.razor",
            r#"<p style="color:red;width:@(w)px;@Extra" onclick="go( 1,'a' );return   false">a</p>
<div style="color:red;width:@(w)px;height:@(h)%;background-color:blue;border:1px solid black" class="b"></div>"#
        ),
        r#"<p style="color: red; width: @(w)px; @Extra" onclick="go(1, 'a'); return false">a</p>
<div
    style="
        color: red;
        width: @(w)px;
        height: @(h)%;
        background-color: blue;
        border: 1px solid black
    "
    class="b"></div>
"#
    );
    // Also in markup inside C# and in files that need the recovery view.
    let out = stable(
        "Template.razor",
        "<style>a{color:red}</style>\n@code{\nRenderFragment F=>@<div><script>go( 1 )</script></div>;\n}",
    );
    assert!(out.starts_with("<style>\n    a {\n"), "{out}");
    assert!(out.contains("            go(1);\n"), "{out}");
}

#[test]
fn nothing_is_added_next_to_inline_razor() {
    // Razor can print `.then()`, `+ 2`, `, b: 2`, `{ }` or nothing at all.
    for code in [
        "load()\n@Rest",
        "load() // note\n@Rest",
        "load() @* note *@\n@Rest\ngo();",
        "const x = 1\n@if (a) { <text>+ 2</text> }",
        "const x = {\n    a: 1\n    @if (b) {\n        <text>, b: 2</text>\n    }\n};",
        "const x = {\n    a: \"a long name that keeps this object literal on several lines of the script\",\n    @Rest\n};",
        "if (ok)\n    @Action\nelse\n    other();",
        "café\n@Rest",
        "load() // note \n@Rest",
        "i++\n@Rest",
        "const x = @Rest\nconst y = @(a)\n    + 1;",
        "const re = /abc/\n@Rest",
        "function f() {\n    return\n    @Rest\n}",
        // Several lines of Razor keep their place.
        "load(\"@Url.Action(\n    \"Index\",\n    \"Home\"\n)\");",
        "const s = \"@Name \\\n  end\";",
        "@if (ok) {\n    var s = @$\"a\nb\";\n}",
        "@if (ok) { <text>const u = 'https://example.com';</text> }\nconst a = `b }\n`; // `",
    ] {
        let out = stable("Next.cshtml", &format!("<script>\n{code}\n</script>"));
        assert!(out.starts_with("<script>\n    "), "{out}");
        assert!(
            same_text(&out, &format!("<script>{code}</script>")),
            "{out}"
        );
    }
    let css = ".a { background: url(\"icon@@2x.png?v=@Version\"); }";
    assert!(
        stable("Escape.cshtml", &format!("<style>{css}</style>"))
            .contains("url(\"icon@@2x.png?v=@Version\");")
    );
    let json =
        "<script type=\"application/json\">\n    { \"id\": @(\n        Id\n    ) }\n</script>\n";
    stable("Json.cshtml", json);
    let path =
        r#"<script type="application/json">{"path":"C:\\","name":"@Name","id":@Id}</script>"#;
    let out = stable("Path.cshtml", path);
    assert!(
        out.contains(r#"{ "path": "C:\\", "name": "@Name", "id": @Id }"#),
        "{out}"
    );
}

fn same_text(a: &str, b: &str) -> bool {
    let text = |s: &str| s.split_whitespace().collect::<String>();
    text(a) == text(b)
}

#[test]
fn inline_code_that_stays_as_written() {
    for text in [
        "<script>const a = ;</script>",
        "<script>@Name (x)</script>",
        "<script>const a=1 @Rest</script>",
        "<style>a{width:10@*x*@px}</style>",
        "<style>a{z-index:987650000;width:@(W)%}</style>",
        "<p onclick=\"// a/\ngo(1)\">a</p>",
        "<p onclick=\"go(@(a // b\n+ c))\">a</p>",
        "<p onclick=\"go(`a;\n  b`)\">a</p>",
        "<p once=\"a-b\">a</p>",
        "<p onclick=\"go( 1 )\n@Rest\">a</p>",
        "<p onclick=\"@Setup\ngo( 1 )\">a</p>",
        "<script>\n@Setup\n/a/g.test( s );\n</script>",
        "<script>\n@Setup\n`a`;\n</script>",
        "<script type=\"application/json\">/* \" */ {\"a\": \"@Name\"}</script>",
        "<script type=\"application/json\">{ 'a': '\"', \"b\": \"@Name\" }</script>",
        "<script type=\"application/json\">\\\"a\" \"@Name\"</script>",
        "<script type=\"text/x-template\"><b>{{ a }}</b></script>",
        "<script lang=\"ts\" type=\"text/typescript\">let a:number=1</script>",
        "<script type=\"@Type\">let a=1</script>",
        "<script src=\"a.js\">let a=1</script>",
        "<p style=\"background:url(&quot;a&quot;)\">a</p>",
        "<p onclick=\"if(a){b()}\">a</p>",
        "<p onclick=\"say(\\'a\\')\">a</p>",
        "<Chart onRender=\"a( 1 )\" Style=\"color:red\" />",
    ] {
        assert_eq!(stable("Kept.razor", text).trim_end(), text);
    }
}

#[test]
fn long_razor_expressions_wrap() {
    assert_eq!(
        stable(
            "Grid.razor",
            r#"<Grid Items="@(items.Where(x=>x.IsOpen&&x.Total>minimum).OrderByDescending(x=>x.Total).Select(x=>x.Customer.Name))" />
<div><p>
Status: @(Model.Value.IsEnabled ? Localize(Labels.EnabledStateOfThisItem) : Localize(Labels.DisabledStateOfThisItem))
</p></div>
<button @onclick="()=>SaveEverythingAsync(firstArgument,secondArgument,thirdArgument,fourthArgument,fifthArgument)">x</button>"#
        ),
        r#"<Grid
    Items="@(items
        .Where(x => x.IsOpen && x.Total > minimum)
        .OrderByDescending(x => x.Total)
        .Select(x => x.Customer.Name))" />
<div>
    <p>
Status: @(Model.Value.IsEnabled
    ? Localize(Labels.EnabledStateOfThisItem)
    : Localize(Labels.DisabledStateOfThisItem))
</p>
</div>
<button
    @onclick="() => SaveEverythingAsync(
        firstArgument,
        secondArgument,
        thirdArgument,
        fourthArgument,
        fifthArgument
    )">x</button>
"#
    );
    // Text before a short expression counts, but does not shatter it.
    let line = "<p>A sentence that takes up most of the available width of this one line, then @(isEnabled ? \"on\" : \"off\")</p>\n";
    assert_eq!(stable("Text.razor", line), line);
    // The operators are indented, also after a comment. The parentheses stay on the line.
    let long = "<p>@(/* note */ firstRatherLongCondition\n    && secondRatherLongCondition\n    && thirdRatherLongCondition\n    && last)</p>\n";
    assert_eq!(stable("Comment.razor", long), long);
}

#[test]
fn utf16_disk_format_preserves_endianness_and_rejects_bad_units() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("Page.razor");
    let run = |cmd: &str| {
        indentforge()
            .arg(cmd)
            .arg(&path)
            .output()
            .unwrap()
            .status
            .code()
    };
    for encode in [u16::to_le_bytes as fn(u16) -> [u8; 2], u16::to_be_bytes] {
        let bytes = |s: &str| s.encode_utf16().flat_map(encode).collect::<Vec<_>>();
        fs::write(&path, bytes("\u{feff}<div><p>☃️🚀</p></div>")).unwrap();
        assert_eq!(run("format"), Some(0));
        assert_eq!(
            fs::read(&path).unwrap(),
            bytes("\u{feff}<div>\n    <p>☃️🚀</p>\n</div>\n")
        );
        assert_eq!(run("check"), Some(0));
    }
    for broken in [&[255u8, 254, 1][..], &[255, 254, 0, 216]] {
        fs::write(&path, broken).unwrap();
        assert_eq!(run("format"), Some(2));
        assert_eq!(fs::read(&path).unwrap(), broken);
    }
}

#[test]
fn web_config_comments_and_css_escapes() {
    assert!(stable("test.recipe.json", "{\n// keep\n\"name\":1,\n}").contains("// keep"));
    for bad in ["{bad:1}", "{\"x\":1 \"y\":2}", "[1,"] {
        assert!(format("invalid.json".as_ref(), bad, None).is_err());
    }
    for input in [
        r"@media screen and (min-width: 0 \0){p{color:red}}",
        "@@media print{p{color:red}}",
    ] {
        let result = stable("theme.css", input);
        assert!(
            result.contains("color: red")
                && result.contains(if input.starts_with("@@") {
                    "@@media"
                } else {
                    r"0 \0"
                })
        );
    }
}

#[test]
fn conditional_templates_keep_branch_boundaries_and_validate_every_view() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let json = root.join("launchSettings.json");
    let router = root.join("Routes.razor");
    let input = r#"{
"profiles":{
//#if (Http)
"http":{
"url":"http://localhost"
//#if (Https)
},
//#else
}
//#endif
//#endif
//#if (Https)
"https":{}
 //#endif
}
}"#;
    assert!(format(&json, input, None).is_err());
    fs::create_dir(root.join(".template.config")).unwrap();
    fs::write(root.join(".template.config/template.json"), "{}").unwrap();
    let out = format(&json, input, None).unwrap();
    assert!(out.contains("      \"url\": \"http://localhost\""));
    assert!(out.contains("//#if (Https)\n    },\n//#else\n    }"));
    assert_eq!(format(&json, &out, None).unwrap(), out);
    for broken in [
        input.replace("\"https\":{}", "\"https\":"),
        input.replace("//#else\n", "//#else\n//#else\n"),
        input.replace("//#endif", ""),
    ] {
        assert!(format(&json, &broken, None).is_err());
    }
    let raw =
        "{\n////#if (Auth)\n///*\nHelp text.\n//*/\n//  \"x\":1,\n////#endif\n\"key\":true\n}";
    let out = format(&json, raw, None).unwrap();
    assert!(out.contains("///*\nHelp text.\n//*/\n//  \"x\":1,"));
    assert!(out.contains("  \"key\": true"));
    let input = "@*#if (Auth)\n<Router AppAssembly=\"a\" NotFoundPage=\"b\">\n##else\n<Router AppAssembly=\"c\">\n##endif*@\n<Found />\n</Router>";
    let out = format(&router, input, Some(32)).unwrap();
    assert!(out.contains("<Router\n    AppAssembly=\"a\""));
    assert!(out.contains("##endif*@\n    <Found />\n</Router>"));
    assert_eq!(format(&router, &out, Some(32)).unwrap(), out);
    // The lines of a template keep their order.
    let config = "root=true\n[*]\nindentforge_sort_imports=true\n";
    fs::write(root.join(".editorconfig"), config).unwrap();
    let script = "<script type=\"module\">\nimport z from \"z\";\nimport a from \"a\";\n</script>";
    let out = format(&router, &input.replace("<Found />", script), None).unwrap();
    assert!(out.contains("from \"z\";\n        import a"));
    fs::remove_file(root.join(".editorconfig")).unwrap();
    // A template between `}` and `else` is not a comment.
    let page = "@foreach (var a in b)\n{\n    if (a)\n    {\n        <p>x</p>\n    }\n@*#if (Auth)\n    else if (c)\n    {\n        <p>y</p>\n    }\n##endif*@\n    else\n    {\n        <p>z</p>\n    }\n}\n";
    assert_eq!(format(&router, page, None).unwrap(), page);
    assert!(
        format(
            &router,
            &input.replace("<Router AppAssembly=\"c\">", "<Bad>"),
            None
        )
        .is_err()
    );
}

#[test]
fn disabled_simple_csharp_branch_is_preserved() {
    let disabled = "#if OPTIONAL_FEATURE\n    void Test() { Call(; }\n#endif";
    let out = stable(
        "Feature.cs",
        &format!("class C {{\n{disabled}\nvoid Run(){{Go();}}\n}}"),
    );
    assert!(out.contains(disabled));
    assert!(out.contains("        Go();"));
    for input in [
        format!("#define OPTIONAL_FEATURE\n{disabled}"),
        disabled.replace("OPTIONAL_FEATURE", "true"),
        format!("{disabled}\nclass Bad{{"),
        disabled.replace("#endif", ""),
    ] {
        assert!(format("Bad.cs".as_ref(), &input, None).is_err());
    }
}

#[test]
fn preserve_non_source_files_without_bypassing_syntax_errors() {
    for (name, data) in [
        ("Args.config", "-Foo one\r\n-Bar \"two words\""),
        ("Empty.config", ""),
        (
            "Snapshot.Encoded.html",
            "<p>  HtmlEncode[[<not-a-tag>]]  </p>",
        ),
    ] {
        assert_eq!(stable(name, data), data);
    }
    assert!(format("Bad.config".as_ref(), "<open>", None).is_err());
    assert!(format("Bad.Encoded.html".as_ref(), "<open>", None).is_err());
    assert!(format("Root.cs".as_ref(), "class C;\n}", None).is_err());
}

#[test]
fn inline_ignore_preserves_csharp_nodes_and_ranges() {
    let source = r#"// csharpier-ignore - copied verbatim
class Raw   { int    x; }
class Demo{
// indentforge-ignore
[Attr] void  Keep( int a ){F( a );}
void Run(){
// csharpier-ignore
if(x==1){Q(  2 );}else{R();}
var o=new Demo{
// csharpier-ignore-start -- aligned columns
    A    = 1,
    Long = 2,
// csharpier-ignore-end
B=3};
// indentforge-ignore-start
// indentforge-ignore-start
Nested(  );
// indentforge-ignore-end
X(   1 );  Y(  2 );
// indentforge-ignore-end - resume
Z(  3 );
}}"#;
    let out = stable("Demo.cs", source);
    for preserved in [
        "class Raw   { int    x; }",
        "[Attr] void  Keep( int a ){F( a );}",
        "if(x==1){Q(  2 );}else{R();}",
        "    A    = 1,\n    Long = 2,",
        "X(   1 );  Y(  2 );",
    ] {
        assert!(out.contains(preserved), "{out}");
    }
    for formatted in ["class Demo\n{", "void Run()", "B = 3", "Z(3);"] {
        assert!(out.contains(formatted), "{out}");
    }
    let out = stable(
        "Demo.razor",
        "@code {\n// indentforge-ignore\nint  a=1; int b=2;}",
    );
    assert!(out.contains("int  a=1;\n    int b = 2;"), "{out}");
}

#[test]
fn inline_ignore_preserves_xml_elements_and_ranges() {
    let source = r#"<Project><!-- csharpier-ignore - hand formatted -->
<Target   Name="X"><Task    /></Target><ItemGroup>
<!-- indentforge-ignore-start -->
<A   />  <B   />
<!-- indentforge-ignore-end --><C   /></ItemGroup></Project>"#;
    let out = stable("App.csproj", source);
    assert!(out.contains(r#"<Target   Name="X"><Task    /></Target>"#));
    assert!(out.contains("<A   />  <B   />"));
    assert!(out.contains("\n    <C />\n"));
}

#[test]
fn inline_ignore_preserves_razor_markup() {
    let component = r#"<Widget   Value = "@(a+b)"><span   id = "k">@(x+y)</span></Widget>"#;
    let source = format!(
        "@if(ok){{@* indentforge-ignore - preserve layout *@\n{component}<Next   Value = \"@(a+b)\"/>}}"
    );
    let out = stable("Page.razor", &source);
    assert!(out.contains(component), "{out}");
    assert!(
        out.contains("@if (ok)") && out.contains(r#"<Next Value="@(a + b)" />"#),
        "{out}"
    );

    for (start, end) in [
        ("indentforge-ignore-start", "indentforge-ignore-end"),
        ("@formatter:off", "@formatter:on"),
    ] {
        let range = format!("@* {start} *@\n  <i   id = \"a\">@(x+y)</i>  <b>two</b>\n@* {end} *@");
        let out = stable(
            "Page.cshtml",
            &format!("<div>{range}<p   id = \"b\">@(x+y)</p></div>"),
        );
        assert!(out.contains(&range), "{out}");
        assert!(out.contains(r#"<p id="b">@(x + y)</p>"#), "{out}");
    }
}

#[test]
fn inline_ignore_only_matches_directives_and_keeps_validation() {
    let out = stable(
        "Demo.cs",
        r#"var s="// csharpier-ignore";
var a=1;
// indentforge-ignore this is prose
var b=2;
/* // indentforge-ignore */
var c=3;"#,
    );
    assert!(out.contains("a = 1;") && out.contains("b = 2;") && out.contains("c = 3;"));
    let markup = stable(
        "Page.razor",
        "<!-- @* indentforge-ignore *@ -->@* indentforge-ignore in prose *@<Widget    />",
    );
    assert!(markup.ends_with("<Widget />\n"), "{markup}");
    let dir = tempdir().unwrap();
    for (name, source) in [
        ("Demo.cs", "// indentforge-ignore-start\nint x=1;"),
        ("Demo.cs", "// csharpier-ignore\nclass Broken{"),
        ("App.xml", "<R><!-- csharpier-ignore-end --></R>"),
        ("App.xml", "<R><!-- indentforge-ignore --><Bad></R>"),
        ("Page.razor", "@* indentforge-ignore *@<div><b></i></div>"),
        (
            "Page.cshtml",
            "<div>@* indentforge-ignore-start *@</div>@* indentforge-ignore-end *@",
        ),
        ("Page.razor", "@* indentforge-ignore-end *@"),
    ] {
        assert!(
            format(&dir.path().join(name), source, None).is_err(),
            "{source}"
        );
    }
}

#[test]
fn cache_is_on_by_default() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let home = dir.path().join("home");
    fs::create_dir_all(&root).unwrap();
    let run_in = |home: &Path, args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_indentforge"));
        command.current_dir(&root).args(args);
        for name in ["XDG_CACHE_HOME", "LOCALAPPDATA", "HOME"] {
            command.env(name, home);
        }
        command.stdin(Stdio::null()).output().unwrap()
    };
    let run = |args: &[&str]| run_in(&home, args);
    let cache = if cfg!(target_os = "macos") {
        home.join("Library/Caches/indentforge/clean-files")
    } else {
        home.join("indentforge/clean-files")
    };
    fs::write(root.join("A.cs"), "class A\n{\n    int x;\n}\n").unwrap();
    // Nothing to remember when the result goes to stdout or the cache is off.
    for args in [
        &["A.cs"][..],
        &["--stdin-filepath", "A.cs"],
        &["check", "--no-cache"],
    ] {
        assert!(run(args).status.success(), "{args:?}");
        assert!(!cache.exists(), "{args:?}");
    }
    assert!(run(&["check"]).status.success());
    let first = fs::read(&cache).unwrap();
    assert!(first.len() > 20);
    // A damaged cache starts over, and an unusable directory only means no cache.
    fs::write(&cache, "damaged").unwrap();
    assert!(run(&["check"]).status.success());
    assert_eq!(fs::read(&cache).unwrap().len(), first.len());
    let blocked = root.join("A.cs");
    assert!(run_in(&blocked, &["check"]).status.success());
    // Both options together make no sense.
    let both = run(&["check", "--no-cache", "--cache", "x"]);
    assert_eq!(both.status.code(), Some(2));
}

#[test]
fn cache_skips_only_unchanged_clean_files() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_indentforge"))
            .current_dir(root)
            .args(args)
            .args(["--cache", "clean.cache"])
            .output()
            .unwrap()
            .status
            .code()
    };
    let entries = || fs::read(root.join("clean.cache")).map_or(0, |data| (data.len() - 20) / 8);
    fs::write(root.join("A.cs"), "class A{int x;}").unwrap();
    fs::write(root.join("B.cs"), "class B\n{\n    int x;\n}\n").unwrap();
    assert_eq!(run(&["check"]), Some(1));
    assert_eq!(entries(), 1);
    assert_eq!(run(&["check"]), Some(1));
    assert_eq!(run(&["format", "."]), Some(0));
    assert_eq!(run(&["check"]), Some(0));
    assert_eq!(entries(), 2);
    assert_eq!(run(&["check"]), Some(0));
    assert_eq!(entries(), 2);
    // Settings, width and content each invalidate an entry.
    assert_eq!(run(&["check", "--width", "10"]), Some(0));
    assert_eq!(entries(), 4);
    let config = root.join(".editorconfig");
    fs::write(&config, "root=true\n[*.cs]\nindent_size=2\n").unwrap();
    assert_eq!(run(&["check"]), Some(1));
    fs::remove_file(&config).unwrap();
    fs::write(root.join("B.cs"), "class B{").unwrap();
    assert_eq!(run(&["check"]), Some(2));
    // Preserved files stay clean even where the settings are invalid.
    fs::remove_file(root.join("B.cs")).unwrap();
    fs::write(root.join("Empty.config"), "").unwrap();
    fs::write(&config, "root=true\n[*.config]\nindent_size=0\n").unwrap();
    assert_eq!(run(&["check"]), Some(0));
    // A mistyped path must not destroy a source file, and a bad one fails before any write.
    let dirty = "class A{}";
    fs::write(root.join("A.cs"), dirty).unwrap();
    for cache in ["A.cs", "missing/clean.cache"] {
        let status = Command::new(env!("CARGO_BIN_EXE_indentforge"))
            .current_dir(root)
            .args(["format", ".", "--cache", cache])
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(2));
        assert_eq!(fs::read_to_string(root.join("A.cs")).unwrap(), dirty);
    }
}

#[test]
fn editorconfig_changes_apply_to_the_next_call() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("A.cs");
    let with = |rule: &str| {
        let config = format!("root=true\n[*.cs]\n{rule}\n");
        fs::write(dir.path().join(".editorconfig"), config).unwrap();
        format(&path, "class A{int x;}", None)
    };
    assert!(with("indent_size=2").unwrap().contains("\n  int x;"));
    assert!(with("indent_size=3").unwrap().contains("\n   int x;"));
    // As in other tools, an invalid line has no effect on the others.
    assert!(
        with("dotnet_naming_symbols.a.required_modifiers =\nnot a pair\nindent_size=2")
            .unwrap()
            .contains("\n  int x;")
    );
}

#[test]
fn generated_code_and_byte_order_marks() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join(".editorconfig"),
        "root=true\n[Client.cs]\ngenerated_code=true\n",
    )
    .unwrap();
    let run = |name: &str, src: &str| format(&dir.path().join(name), src, None).unwrap();
    let class = "class A{}";
    for header in [
        "// <auto-generated />\n",
        "// Copyright\n\n/* <autogenerated>\n */ ",
        "/*/ <Auto-Generated /> */\n",
    ] {
        let src = format!("{header}{class}");
        assert_eq!(run("A.cs", &src), src);
    }
    assert_eq!(run("Client.cs", class), class);
    let formatted = "class A\n{\n}\n";
    assert_eq!(run("A.cs", class), formatted);
    let late = format!("{class}\n// <auto-generated />\n");
    assert_ne!(run("A.cs", &late), late);
    assert_eq!(
        run("A.cs", &format!("\u{feff}\u{feff}{class}")),
        format!("\u{feff}{formatted}")
    );
    // Razor pages keep both, as in 0.4.0.
    let page = "\u{feff}\u{feff}@page\n<p>x</p>\n";
    assert_eq!(run("A.cshtml", page), page);
}

#[test]
fn ci_reports() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/A,1%.cs"), "class A\n{\n    int x ;\n}\n").unwrap();
    fs::write(root.join("src/B;].cs"), "class B{").unwrap();
    fs::write(root.join("Clean.cs"), "class C\n{\n}\n").unwrap();
    let run = |args: &[&str]| {
        let output = indentforge().current_dir(root).args(args).output().unwrap();
        (
            output.status.code(),
            String::from_utf8(output.stdout).unwrap(),
        )
    };
    let report = |format| run(&["check", ".", "--output-format", format]);
    let hint = "Not formatted. Run `indentforge format` on this file.";
    let (code, github) = report("github");
    assert_eq!(code, Some(2));
    let first = format!("::error file=src/A%2C1%25.cs,line=3,title=Indentforge::{hint}\n");
    assert!(github.starts_with(&first), "{github}");
    assert!(github.contains("::error file=src/B;].cs,line=1,title=Indentforge::invalid C#"));
    let (_, azure) = report("azure");
    let prefix = "##vso[task.logissue type=error;sourcepath=src/";
    assert!(azure.starts_with(&format!("{prefix}A,1%AZP25.cs;linenumber=3]{hint}\n")));
    assert!(azure.contains(&format!("{prefix}B%3B%5D.cs;linenumber=1]invalid C#")));
    let (_, gitlab) = report("gitlab");
    let entries: serde_json::Value = serde_json::from_str(&gitlab).unwrap();
    assert_eq!(entries.as_array().unwrap().len(), 2);
    assert_eq!(entries[0]["location"]["path"], "src/A,1%.cs");
    assert_eq!(entries[0]["location"]["lines"]["begin"], 3);
    assert_eq!(entries[0]["description"], hint);
    assert_eq!(entries[0]["check_name"], "indentforge");
    assert_eq!(entries[0]["severity"], "minor");
    assert_ne!(entries[0]["fingerprint"], entries[1]["fingerprint"]);
    // A missing final newline is on the last line. CI passes absolute paths too.
    fs::write(root.join("Clean.cs"), "class C\n{\n}").unwrap();
    let file = root.join("Clean.cs");
    let (code, github) = run(&["check", file.to_str().unwrap(), "--output-format", "github"]);
    assert_eq!(code, Some(1));
    assert!(
        github.starts_with("::error file=Clean.cs,line=3,"),
        "{github}"
    );
    fs::write(root.join("Clean.cs"), "class C\n{\n}\n").unwrap();
    // GitLab needs a valid report for a clean project too.
    let clean = run(&["check", "Clean.cs", "--output-format", "gitlab"]);
    assert_eq!(clean, (Some(0), "[]\n".into()));
    assert_eq!(run(&["diff", ".", "--output-format", "github"]).0, Some(2));
}
