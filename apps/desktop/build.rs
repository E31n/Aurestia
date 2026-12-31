//! Put the icon and Cargo version in the Windows executable.

fn main() {
    println!("cargo::rerun-if-changed=aurestia.rc");
    println!("cargo::rerun-if-changed=../../assets/brand/aurestia.ico");
    #[cfg(windows)]
    {
        let version = [
            concat!("AU_MAJOR=", env!("CARGO_PKG_VERSION_MAJOR")),
            concat!("AU_MINOR=", env!("CARGO_PKG_VERSION_MINOR")),
            concat!("AU_PATCH=", env!("CARGO_PKG_VERSION_PATCH")),
            concat!("AU_VERSION=\"", env!("CARGO_PKG_VERSION"), "\""),
        ];
        if let Err(error) = embed_resource::compile("aurestia.rc", &version).manifest_optional() {
            println!("cargo::warning=the program has no Windows resources: {error}");
        }
    }
}
