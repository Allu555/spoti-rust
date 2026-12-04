fn main() {
    #[cfg(windows)]
    let _ = embed_resource::compile("icon.rc", embed_resource::NONE);
}
