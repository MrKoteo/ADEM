//! Локализация: загрузка строк из `data/lang/<язык>/**.json` и кэш текущего
//! языка. Файлы содержат массивы записей с полем `id`; каждый строковый
//! атрибут записи превращается в ключ `домен.id.атрибут`.
//!
//! Данные читаются один раз при запуске и при смене языка. UI обращается к
//! готовому кэшу через [`Localization::get`], без чтения файлов на кадр.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use bevy::prelude::*;

/// Каталог локализаций.
const LANG_DIR: &str = "data/lang";

/// Язык по умолчанию и запасной вариант, если в `settings.json` указан отсутствующий язык.
pub const DEFAULT_LANGUAGE: &str = "ru";

/// Текущая локализация и список доступных языков.
#[derive(Resource, Default, Debug)]
pub struct Localization {
    language: String,
    entries: HashMap<String, String>,
    languages: Vec<String>,
    language_names: Vec<String>,
}

impl Localization {
    /// Загружает локализацию из `data/lang`; если языка нет, берёт первый доступный (или `ru`).
    pub fn load(language: &str) -> Self {
        let languages = scan_languages();
        let chosen = if languages.iter().any(|item| item == language) {
            language.to_string()
        } else {
            languages
                .first()
                .cloned()
                .unwrap_or_else(|| DEFAULT_LANGUAGE.to_string())
        };
        let mut entries = HashMap::new();
        let mut language_names = Vec::with_capacity(languages.len());
        for code in &languages {
            let loaded = load_language_entries(code);
            language_names.push(
                loaded
                    .get("lang.name.text")
                    .cloned()
                    .unwrap_or_else(|| code.clone()),
            );
            if code == &chosen {
                entries = loaded;
            }
        }
        Self {
            language: chosen,
            entries,
            languages,
            language_names,
        }
    }

    /// Меняет язык и перечитывает файлы локализации.
    pub fn reload(&mut self, language: &str) {
        if self.languages.is_empty() {
            self.languages = scan_languages();
            self.language_names = self
                .languages
                .iter()
                .map(|code| load_language_entries(code).remove("lang.name.text").unwrap_or_else(|| code.clone()))
                .collect();
        }
        if self.language != language {
            self.language = language.to_string();
        }
        self.reload_entries();
    }
    fn reload_entries(&mut self) {
        self.entries = load_language_entries(&self.language);
    }

    /// Код текущего языка (имя каталога в `data/lang`).
    pub fn language(&self) -> &str {
        &self.language
    }
    /// Доступные языки (имена каталогов с файлами локализации).
    pub fn languages(&self) -> &[String] {
        &self.languages
    }
    /// Название языка для интерфейса из ключа `lang.name.text` его файлов.
    pub fn language_name(&self, index: usize) -> &str {
        self.language_names
            .get(index)
            .map(String::as_str)
            .or_else(|| self.languages.get(index).map(String::as_str))
            .unwrap_or("")
    }

    /// Строка по ключу. При отсутствии ключа возвращается сам ключ.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.entries.get(key).map(String::as_str).unwrap_or(key)
    }

    /// Строка по ключу, если она есть.
    pub fn optional(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    /// Подставляет аргументы в шаблон с `{}` слева направо.
    pub fn format(&self, key: &str, args: &[&str]) -> String {
        Self::format_template(self.get(key), args)
    }

    /// Подставляет аргументы в произвольный шаблон с `{}` слева направо.
    pub fn format_template(template: &str, args: &[&str]) -> String {
        let mut text = template.to_string();
        for arg in args {
            let Some(position) = text.find("{}") else {
                break;
            };
            text.replace_range(position..position + 2, arg);
        }
        text
    }
}

/// Стартовая загрузка языка из настроек (PreStartup, до сборки UI).
pub fn load_localization(settings: Res<Settings>, mut localization: ResMut<Localization>) {
    *localization = Localization::load(&settings.language);
}

use crate::app::settings::Settings;

/// Сканирует `data/lang`: языком считается каталог, в котором есть хотя бы
/// один JSON-файл локализации (рекурсивно).
fn scan_languages() -> Vec<String> {
    let mut languages = Vec::new();
    let Ok(entries) = fs::read_dir(LANG_DIR) else {
        languages.push(DEFAULT_LANGUAGE.to_string());
        return languages;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        collect_json_files(&path, &mut files);
        if files.is_empty() {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
            languages.push(name.to_string());
        }
    }
    languages.sort();
    if languages.is_empty() {
        languages.push(DEFAULT_LANGUAGE.to_string());
    }
    languages
}

/// Собирает JSON-файлы каталога рекурсивно.
fn collect_json_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_json_files(&path, out);
        } else if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        {
            out.push(path);
        }
    }
}

/// Читает все файлы языка в плоский кэш `ключ -> строка`.
fn load_language_entries(language: &str) -> HashMap<String, String> {
    let root = Path::new(LANG_DIR).join(language);
    let mut files = Vec::new();
    collect_json_files(&root, &mut files);
    files.sort();
    let mut entries = HashMap::new();
    for path in &files {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                warn!("Локализация: {} не прочитан ({error})", path.display());
                continue;
            }
        };
        let json: serde_json::Value = match serde_json::from_str(&text) {
            Ok(json) => json,
            Err(error) => {
                warn!("Локализация: {} не разобран ({error})", path.display());
                continue;
            }
        };
        let Some(domains) = json.as_object() else {
            warn!(
                "Локализация: {} должен содержать объект с массивами",
                path.display()
            );
            continue;
        };
        for (domain, value) in domains {
            let Some(records) = value.as_array() else {
                continue;
            };
            for record in records {
                let Some(record) = record.as_object() else {
                    continue;
                };
                let Some(id) = record.get("id").and_then(|value| value.as_str()) else {
                    continue;
                };
                for (field, value) in record {
                    if field == "id" {
                        continue;
                    }
                    let Some(text) = value.as_str() else {
                        continue;
                    };
                    entries.insert(format!("{domain}.{id}.{field}"), text.to_string());
                }
            }
        }
    }
    debug!(
        "Локализация: язык {language}, файлов {}, строк {}",
        files.len(),
        entries.len()
    );
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_replaces_placeholders_in_order() {
        let mut localization = Localization::default();
        localization
            .entries
            .insert("ui.test.text".to_string(), "Мир: {} × {}".to_string());
        assert_eq!(localization.format("ui.test.text", &["10", "20"]), "Мир: 10 × 20");
    }

    #[test]
    fn missing_key_falls_back_to_key() {
        let localization = Localization::default();
        assert_eq!(localization.get("item.missing.name"), "item.missing.name");
    }

    #[test]
    fn russian_localization_loads_from_data() {
        let localization = Localization::load("ru");
        assert!(localization.languages().iter().any(|language| language == "ru"));
        assert_eq!(localization.language_name(0), "Русский");
        assert_eq!(localization.get("item.rock.name"), "Камень");
        assert_eq!(localization.get("ui.back.text"), "Назад");
        assert_eq!(
            localization.format("ui.generation_seed.text", &[]),
            localization.get("ui.generation_seed.text")
        );
    }
}
