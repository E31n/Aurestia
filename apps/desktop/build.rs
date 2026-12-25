//! Puts the logo into the program file on Windows.

fn main() {
    println!("cargo::rerun-if-changed=aurestia.rc");
    println!("cargo::rerun-if-changed=../../assets/brand/aurestia.ico");
    #[cfg(windows)]
    if let Err(error) = embed_resource::compile("aurestia.rc", embed_resource::NONE).manifest_optional() {
        println!("cargo::warning=the program has no icon: {error}");
    }
}
