//! Bindet das Nova-Icon in die Windows-Programmdatei ein.

fn main() {
    println!("cargo:rerun-if-changed=assets/nova.ico");
    // Das Build-Skript läuft auf dem Rechner, der baut. Auf Windows wird
    // die Icon-Ressource in die EXE eingebunden.
    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/nova.ico");
            res.set("ProductName", "Nova");
            res.set("FileDescription", "Nova für den Desktop");
            res.set("CompanyName", "Nova");
            res.set("OriginalFilename", "nova.exe");
            res.compile()
                .expect("Icon-Ressource konnte nicht gebaut werden");
        }
    }
}
