use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let web_dist = manifest_dir.join("../../web/dist");
    let chunks_dir = web_dist.join("chunks");

    println!("cargo:rerun-if-changed={}", web_dist.display());
    println!("cargo:rerun-if-changed={}", chunks_dir.display());

    let mut entries: Vec<(String, String)> = Vec::new();
    if let Ok(read_dir) = fs::read_dir(&chunks_dir) {
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("js") {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) {
                    println!("cargo:rerun-if-changed={}", path.display());
                    let abs = fs::canonicalize(&path).unwrap_or(path);
                    let normalized = abs.to_string_lossy().replace('\\', "/");
                    entries.push((name, normalized));
                }
            }
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut generated = String::from("pub fn get_chunk(name: &str) -> Option<&'static str> {\n    match name {\n");
    for (name, path) in entries {
        generated.push_str(&format!(
            "        {:?} => Some(include_str!({:?})),\n",
            name, path
        ));
    }
    generated.push_str("        _ => None,\n    }\n}\n");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("web_chunks.rs"), generated).expect("write web_chunks.rs");
}
