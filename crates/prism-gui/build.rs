use std::{collections::BTreeMap, env, fmt::Write, fs, path::PathBuf};

fn catalog(locale: &str) -> BTreeMap<String, String> {
    let path = format!("../../messages/{locale}.json");
    println!("cargo:rerun-if-changed={path}");
    serde_json::from_str(&fs::read_to_string(path).expect("missing language file")).unwrap()
}

fn placeholders(text: &str) -> Vec<&str> {
    let mut arguments = text
        .split('{')
        .skip(1)
        .map(|part| part.split_once('}').expect("unfinished placeholder").0)
        .collect::<Vec<_>>();
    arguments.sort_unstable();
    arguments
}

fn main() {
    // Keep the JSON files as the source of truth. Address translations by Rust
    // fields so misspellings fail at compile time, including inside dialogs.
    let en = catalog("en");
    let zh = catalog("zh-CN");
    assert!(en.keys().eq(zh.keys()), "locale key sets must match");
    let mut output = String::from("#[allow(dead_code)]\npub struct Strings {\n");
    for (key, value) in &en {
        assert!(
            !value.trim().is_empty() && !zh[key].trim().is_empty(),
            "empty translation for {key}"
        );
        assert_eq!(
            placeholders(value),
            placeholders(&zh[key]),
            "mismatched parameters for {key}"
        );
        writeln!(output, "    pub {key}: &'static str,").unwrap();
    }
    output.push_str("}\n");
    for (name, messages) in [("EN", en), ("ZH", zh)] {
        writeln!(output, "pub static {name}: Strings = Strings {{").unwrap();
        for (key, value) in messages {
            writeln!(output, "    {key}: {value:?},").unwrap();
        }
        output.push_str("};\n");
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("strings.rs"),
        output,
    )
    .unwrap();

    #[cfg(windows)]
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../prism/icons/icon.ico");
        println!("cargo:rerun-if-changed=windows.manifest");
        println!("cargo:rerun-if-env-changed=PRISM_VERSION");
        let version =
            env::var("PRISM_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into());
        winresource::WindowsResource::new()
            .set_manifest_file("windows.manifest")
            .set("ProductVersion", &version)
            .set("FileVersion", &version)
            .set_icon("../prism/icons/icon.ico")
            .set("ProductName", "Prism")
            .set("FileDescription", "Prism")
            .compile()
            .expect("embed Prism icon");
    }
}
