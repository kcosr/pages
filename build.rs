fn main() {
    println!("cargo:rerun-if-changed=web/dist");
    assert!(
        std::path::Path::new("web/dist/index.html").is_file(),
        "Build the management UI first with npm ci --prefix web && npm run build --prefix web"
    );
}
