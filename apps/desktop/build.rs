//! Ícone e dados do programa que o Windows mostra no Explorer.

fn main() {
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
