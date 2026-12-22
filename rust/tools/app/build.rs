fn main() {
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed=lang");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let config = slint_build::CompilerConfiguration::new()
        .with_edition((1, 19))
        .with_style(String::from("fluent"))
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_bundled_translations("lang");
    slint_build::compile_with_config("ui/app.slint", config).expect("ui/app.slint");
    // 图标和程序名称需要 Windows SDK 的 rc.exe；在其他系统上交叉检查时跳过。
    if cfg!(windows) {
        winresource::WindowsResource::new()
            .set_icon("ui/icons/app.ico")
            .set("ProductName", "ASUS Laptop Control")
            .set("FileDescription", "ASUS Laptop Control")
            .compile()
            .expect("Windows resources");
    }
}
