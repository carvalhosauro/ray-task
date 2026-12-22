fn main() {
    // Debug info do Slint só no perfil debug: os testes de UI usam a API ElementHandle
    // (achar elementos por rótulo, posição real). O release fica igual.
    let debug_profile = std::env::var("PROFILE").is_ok_and(|p| p == "debug");
    let config = slint_build::CompilerConfiguration::new().with_style("cupertino".into()).with_debug_info(debug_profile);
    slint_build::compile_with_config("ui/app.slint", config).expect("falha ao compilar a UI Slint");
    // Ícone do .exe (Explorer, barra de tarefas, atalho do menu Iniciar); o mesmo do MSI.
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=wix/Product.ico");
        winresource::WindowsResource::new().set_icon("wix/Product.ico").compile().expect("falha ao embutir o ícone");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // O binário avulso distribuído pelo instalador não tem um bundle .app.
        let object = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("dock_icon.o");
        let target = std::env::var("TARGET").unwrap();
        println!("cargo:rerun-if-changed=src/dock_icon.m");
        let status = std::process::Command::new("xcrun")
            .args(["--sdk", "macosx", "clang", "-target", &target, "-fobjc-arc", "-c", "src/dock_icon.m", "-o"])
            .arg(&object)
            .status()
            .expect("falha ao executar o compilador do macOS");
        assert!(status.success(), "falha ao compilar o ícone do Dock");
        println!("cargo:rustc-link-arg-bin=ray-task={}", object.display());
    }
}
