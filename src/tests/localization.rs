//! Тесты проверки локализации: реальные данные проходят без ошибок, а
//! ошибки структуры и пропущенные ключи возвращаются с местом (файл, домен,
//! id, поле).

use std::fs;
use std::path::{Path, PathBuf};

use crate::app::localization::validate_language_dir;

/// Временный каталог языка, очищенный от прошлых запусков.
fn temp_language_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "adem_localization_{name}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("временный каталог локализации");
    dir
}

/// Русская локализация из `data/lang/ru` полна и корректна.
#[test]
fn russian_localization_passes_validation() {
    let issues = validate_language_dir(Path::new("data/lang/ru"));
    assert!(issues.is_empty(), "ошибки локализации: {issues:#?}");
}

/// Проверка находит битый JSON, дубли, неверные поля и пропущенные ключи,
/// указывая файл, домен, id и поле.
#[test]
fn localization_validation_reports_errors_with_location() {
    let dir = temp_language_dir("broken");
    fs::write(
        dir.join("a.json"),
        r#"{"item":[{"id":"rock","name":"Камень"}]}"#,
    )
    .expect("первый файл");
    fs::write(
        dir.join("b.json"),
        r#"{"item":[{"id":"rock","name":"Другой камень"}]}"#,
    )
    .expect("файл с дублем");
    fs::write(
        dir.join("bad.json"),
        "{\n  \"item\": [\n    {\"id\": \"x\", \"name\": }\n  ]\n}",
    )
    .expect("битый JSON");
    fs::write(
        dir.join("fields.json"),
        r#"{"item":[{"id":"bad_field","name":42},{"name":"без id"},{"id":"empty","name":"   "}]}"#,
    )
    .expect("файл с плохими полями");

    let issues = validate_language_dir(&dir);
    let all = issues.join("\n");

    assert!(
        issues.iter().any(|issue| {
            issue.contains("bad.json")
                && issue.contains("некорректный JSON")
                && issue.contains("line 3")
        }),
        "нет ошибки JSON со строкой и файлом: {all}"
    );
    assert!(
        issues.iter().any(|issue| {
            issue.contains("b.json")
                && issue.contains("item[0]")
                && issue.contains("id \"rock\"")
                && issue.contains("поле \"name\"")
                && issue.contains("повтор ключа item.rock.name")
                && issue.contains("a.json")
        }),
        "нет ошибки дубля с обоими местами: {all}"
    );
    assert!(
        issues.iter().any(|issue| {
            issue.contains("fields.json")
                && issue.contains("item[0]")
                && issue.contains("id \"bad_field\"")
                && issue.contains("поле \"name\"")
                && issue.contains("должно быть строкой")
        }),
        "нет ошибки нестрокового поля: {all}"
    );
    assert!(
        issues.iter().any(|issue| {
            issue.contains("fields.json")
                && issue.contains("item[1]")
                && issue.contains("поле \"id\"")
        }),
        "нет ошибки отсутствующего id: {all}"
    );
    assert!(
        issues.iter().any(|issue| {
            issue.contains("fields.json")
                && issue.contains("item[2]")
                && issue.contains("id \"empty\"")
                && issue.contains("пустая строка")
        }),
        "нет ошибки пустой строки: {all}"
    );
    assert!(
        issues.iter().any(|issue| {
            issue.contains(&dir.display().to_string())
                && issue.contains("отсутствует ключ item.stick.name")
                && issue.contains("предмет stick")
        }),
        "нет ошибки пропущенного обязательного ключа: {all}"
    );
    assert!(
        !all.contains("отсутствует ключ item.rock.name"),
        "существующий ключ item.rock.name ошибочно считается пропущенным: {all}"
    );

    let _ = fs::remove_dir_all(&dir);
}
