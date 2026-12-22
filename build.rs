#[path = "src/icon.rs"]
mod icon;

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=build.rs");

    let sizes = [16u32, 20, 24, 32, 48, 64, 128];
    let images: Vec<_> = sizes.iter().map(|&s| icon::image(s, [0x8b, 0x7c, 0xf6])).collect();
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (size, image) in sizes.iter().zip(&images) {
        ico.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((image.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += image.len() as u32;
    }
    ico.extend(images.concat());

    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("ghost.ico");
    std::fs::write(&path, ico).unwrap();
    winresource::WindowsResource::new()
        .set_icon(path.to_str().unwrap())
        .set("FileDescription", "Ghostpane")
        .set("ProductName", "Ghostpane")
        .compile()
        .unwrap();
}
