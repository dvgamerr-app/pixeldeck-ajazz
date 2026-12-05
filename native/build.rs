fn main() {
	// Embed the app icon and version information in the Windows executable.
	if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
		let mut resource = winresource::WindowsResource::new();
		resource.set_icon("assets/favicon.ico").set("ProductName", "PixelDeck").set("FileDescription", "PixelDeck");
		if let Err(error) = resource.compile() {
			println!("cargo:warning=failed to embed the Windows icon: {error}");
		}
	}
}
