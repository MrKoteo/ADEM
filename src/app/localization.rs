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

#[cfg(any(debug_assertions, test))]
use crate::simulation::crops::CropKind;
#[cfg(any(debug_assertions, test))]
use crate::simulation::entities::{EntityKind, Gender, SocialRole};
#[cfg(any(debug_assertions, test))]
use crate::simulation::items::ItemKind;
#[cfg(any(debug_assertions, test))]
use crate::simulation::moon::MOON_PHASES;
#[cfg(any(debug_assertions, test))]
use crate::simulation::objects::{BuildingKind, ObjectKind};
#[cfg(any(debug_assertions, test))]
use crate::simulation::tile::TileType;
#[cfg(any(debug_assertions, test))]
use crate::simulation::time::{MONTHS_PER_YEAR, Month};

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

/// Результат чтения каталога языка: кэш строк и ошибки структуры файлов.
#[derive(Default)]
struct LoadedLanguage {
    entries: HashMap<String, String>,
    issues: Vec<String>,
}

/// Читает все файлы языка в плоский кэш `ключ -> строка`. Ошибки структуры
/// собираются с путём к файлу, доменом, id и полем; остальные файлы и записи
/// продолжают загружаться, чтобы проверка показала все проблемы сразу.
fn load_language_dir(root: &Path) -> LoadedLanguage {
    let mut loaded = LoadedLanguage::default();
    let mut files = Vec::new();
    collect_json_files(root, &mut files);
    files.sort();
    // Где впервые встретился ключ: нужно, чтобы указать оба места дубля.
    let mut origins: HashMap<String, String> = HashMap::new();
    for path in &files {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                loaded
                    .issues
                    .push(format!("{}: файл не прочитан ({error})", path.display()));
                continue;
            }
        };
        let json: serde_json::Value = match serde_json::from_str(&text) {
            Ok(json) => json,
            Err(error) => {
                // serde_json сам добавляет строку и столбец ошибки.
                loaded
                    .issues
                    .push(format!("{}: некорректный JSON ({error})", path.display()));
                continue;
            }
        };
        let Some(domains) = json.as_object() else {
            loaded.issues.push(format!(
                "{}: корень файла должен быть объектом с массивами",
                path.display()
            ));
            continue;
        };
        for (domain, value) in domains {
            let Some(records) = value.as_array() else {
                loaded.issues.push(format!(
                    "{}: домен \"{domain}\" должен быть массивом записей",
                    path.display()
                ));
                continue;
            };
            for (index, record) in records.iter().enumerate() {
                let Some(record) = record.as_object() else {
                    loaded.issues.push(format!(
                        "{}: {domain}[{index}] должен быть объектом",
                        path.display()
                    ));
                    continue;
                };
                let id = match record.get("id").and_then(|value| value.as_str()) {
                    Some(id) if !id.trim().is_empty() => id,
                    Some(_) => {
                        loaded.issues.push(format!(
                            "{}: {domain}[{index}], поле \"id\": пустой идентификатор",
                            path.display()
                        ));
                        continue;
                    }
                    None => {
                        loaded.issues.push(format!(
                            "{}: {domain}[{index}], поле \"id\": отсутствует строковый идентификатор",
                            path.display()
                        ));
                        continue;
                    }
                };
                for (field, value) in record {
                    if field == "id" {
                        continue;
                    }
                    let place = format!(
                        "{}: {domain}[{index}] (id \"{id}\"), поле \"{field}\"",
                        path.display()
                    );
                    let Some(text) = value.as_str() else {
                        loaded
                            .issues
                            .push(format!("{place}: значение должно быть строкой"));
                        continue;
                    };
                    if text.trim().is_empty() {
                        loaded.issues.push(format!("{place}: пустая строка"));
                        continue;
                    }
                    let key = format!("{domain}.{id}.{field}");
                    if let Some(first) = origins.get(&key) {
                        loaded.issues.push(format!(
                            "{place}: повтор ключа {key} (впервые задан: {first})"
                        ));
                    } else {
                        origins.insert(key.clone(), place);
                    }
                    loaded.entries.insert(key, text.to_string());
                }
            }
        }
    }
    loaded
}

/// Читает локализацию языка и сообщает о проблемах: в debug-сборке полная
/// проверка печатается в консоль, в release — только ошибки чтения файлов.
fn load_language_entries(language: &str) -> HashMap<String, String> {
    let root = Path::new(LANG_DIR).join(language);
    let loaded = load_language_dir(&root);
    #[cfg(debug_assertions)]
    for issue in validation_issues(&root, &loaded) {
        eprintln!("Локализация: {issue}");
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = &root;
        for issue in &loaded.issues {
            warn!("Локализация: {issue}");
        }
    }
    debug!(
        "Локализация: язык {language}, строк {}",
        loaded.entries.len()
    );
    loaded.entries
}

/// Проверяет структуру файлов языка и наличие обязательных ключей контента.
/// Возвращает ошибки с местом (файл, домен, id, поле); пустой список —
/// локализация корректна.
#[cfg(test)]
pub(crate) fn validate_language_dir(dir: &Path) -> Vec<String> {
    let loaded = load_language_dir(dir);
    validation_issues(dir, &loaded)
}

/// Все ошибки загруженного языка: структура файлов плюс отсутствующие
/// обязательные ключи.
#[cfg(any(debug_assertions, test))]
fn validation_issues(root: &Path, loaded: &LoadedLanguage) -> Vec<String> {
    let mut issues = loaded.issues.clone();
    issues.extend(missing_required_keys(&loaded.entries, root));
    issues
}

/// Обязательные ключи локализации: названия языка, предметов, построек,
/// объектов, культур, тайлов, существ, полов, ролей, месяцев и фаз луны.
#[cfg(any(debug_assertions, test))]
fn required_content_keys() -> Vec<(String, String)> {
    let mut keys = Vec::new();
    keys.push((
        "lang.name.text".to_string(),
        "название языка".to_string(),
    ));
    for item in ItemKind::ALL {
        let id = item.id();
        keys.push((format!("item.{id}.name"), format!("предмет {id}")));
    }
    for building in BuildingKind::ALL {
        let id = building_content_id(building);
        keys.push((format!("building.{id}.name"), format!("постройка {id}")));
    }
    for object in ObjectKind::ALL {
        if let Some(id) = object_content_id(object) {
            keys.push((format!("object.{id}.name"), format!("объект {id}")));
        }
    }
    for crop in CropKind::ALL {
        let id = crop.id();
        keys.push((format!("crop.{id}.name"), format!("культура {id}")));
    }
    for value in 0..=TileType::NON_EMPTY_COUNT as u8 {
        if let Some(tile) = TileType::from_discriminant(value) {
            let id = tile_content_id(tile);
            keys.push((format!("tile.{id}.name"), format!("тайл {id}")));
        }
    }
    for entity in EntityKind::ALL {
        let id = entity_content_id(entity);
        keys.push((format!("entity.{id}.name"), format!("существо {id}")));
    }
    for gender in [Gender::Male, Gender::Female] {
        let id = gender_content_id(gender);
        keys.push((format!("gender.{id}.name"), format!("пол {id}")));
    }
    for role in SocialRole::ALL {
        let id = role_content_id(role);
        keys.push((format!("role.{id}.name"), format!("роль {id}")));
    }
    for month in 0..MONTHS_PER_YEAR {
        let id = Month::from_month(month).id();
        keys.push((format!("month.{id}.name"), format!("месяц {id}")));
    }
    for phase in 0..MOON_PHASES {
        keys.push((
            format!("moon_phase.{phase}.name"),
            format!("фаза луны {phase}"),
        ));
    }
    keys
}

/// Какие обязательные ключи отсутствуют в загруженном языке.
#[cfg(any(debug_assertions, test))]
fn missing_required_keys(entries: &HashMap<String, String>, root: &Path) -> Vec<String> {
    let mut issues = Vec::new();
    for (key, owner) in required_content_keys() {
        if !entries.contains_key(&key) {
            issues.push(format!(
                "{}: отсутствует ключ {key} ({owner})",
                root.display()
            ));
        }
    }
    issues
}

/// Строковый id постройки для ключа локализации `building.<id>.name`.
#[cfg(any(debug_assertions, test))]
fn building_content_id(kind: BuildingKind) -> &'static str {
    match kind {
        BuildingKind::Campfire => "campfire",
        BuildingKind::Workshop => "workshop",
        BuildingKind::Furnace => "furnace",
        BuildingKind::Barrel => "barrel",
        BuildingKind::BlastFurnace => "blast_furnace",
        BuildingKind::Storage => "storage",
        BuildingKind::SmithingTable => "smithing_table",
        BuildingKind::Hut => "hut",
        BuildingKind::Mine => "mine",
    }
}

/// Строковый id природного объекта; у построек свой домен `building`.
#[cfg(any(debug_assertions, test))]
fn object_content_id(kind: ObjectKind) -> Option<&'static str> {
    match kind {
        ObjectKind::Tree => Some("tree"),
        ObjectKind::Bush => Some("bush"),
        ObjectKind::Rock => Some("rock"),
        ObjectKind::AppleTree => Some("apple_tree"),
        ObjectKind::CherryBush => Some("cherry_bush"),
        ObjectKind::Building(_) => None,
    }
}

/// Строковый id вида тайла для ключа локализации `tile.<id>.name`.
#[cfg(any(debug_assertions, test))]
fn tile_content_id(kind: TileType) -> &'static str {
    match kind {
        TileType::Empty => "empty",
        TileType::Water => "water",
        TileType::Sand => "sand",
        TileType::Dirt => "dirt",
        TileType::Grass => "grass",
        TileType::ForestGrass => "forest_grass",
        TileType::Stone => "stone",
        TileType::Clay => "clay",
        TileType::Farmland => "farmland",
        TileType::DeepWater => "deep_water",
        TileType::Ocean => "ocean",
        TileType::Mountain => "mountain",
        TileType::Moss => "moss",
        TileType::Mud => "mud",
        TileType::Podzol => "podzol",
        TileType::Gravel => "gravel",
        TileType::Ice => "ice",
        TileType::River => "river",
        TileType::Lava => "lava",
        TileType::Cobblestone => "cobblestone",
    }
}

/// Строковый id вида существа для ключа `entity.<id>.name`.
#[cfg(any(debug_assertions, test))]
fn entity_content_id(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Wolf => "wolf",
        EntityKind::Human => "human",
        EntityKind::Rabbit => "rabbit",
    }
}

/// Строковый id пола для ключа `gender.<id>.name`.
#[cfg(any(debug_assertions, test))]
fn gender_content_id(gender: Gender) -> &'static str {
    match gender {
        Gender::Male => "male",
        Gender::Female => "female",
    }
}

/// Строковый id социальной роли для ключа `role.<id>.name`.
#[cfg(any(debug_assertions, test))]
fn role_content_id(role: SocialRole) -> &'static str {
    match role {
        SocialRole::Unassigned => "unassigned",
        SocialRole::Hunter => "hunter",
        SocialRole::Gatherer => "gatherer",
        SocialRole::Builder => "builder",
        SocialRole::Farmer => "farmer",
        SocialRole::Cook => "cook",
    }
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
