fn main() {
    #[cfg(target_os = "windows")]
    {
        // Без директивы cargo перезапускает build.rs при любом изменении
        // файлов пакета; явная зависимость делает пересборку точнее.
        println!("cargo:rerun-if-changed=icon.ico");
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("icon.ico");
        resource.compile().expect("Не удалось встроить иконку");
    }
}
