//! Ícone e dados do programa que o Windows mostra no Explorer.

fn main() {
    // Só aceita as bibliotecas do próprio Windows. Sem isto, uma com o mesmo nome, salva na pasta do
    // programa, abriria junto com ele.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    println!("cargo::rerun-if-changed=../../assets/brand/BandoLargo.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("../../assets/brand/BandoLargo.ico")
            .set("ProductName", "BandoLargo")
            .set("FileDescription", "BandoLargo");
        if let Err(error) = resource.compile() {
            println!("cargo::warning=programa sem ícone: {error}");
        }
    }
}
