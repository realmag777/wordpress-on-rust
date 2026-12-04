//! Interface strings of the Telegram engine (languages/*.json of the Node engine, keys s1..s216).

use wprust_sdk::Json;
use std::sync::OnceLock;

static EN: &str = include_str!("../lang/en.json");
static RU: &str = include_str!("../lang/ru.json");
static UK: &str = include_str!("../lang/uk.json");

fn table(lang: &str) -> &'static Json {
    static T_EN: OnceLock<Json> = OnceLock::new();
    static T_RU: OnceLock<Json> = OnceLock::new();
    static T_UK: OnceLock<Json> = OnceLock::new();
    match lang {
        "ru" => T_RU.get_or_init(|| serde_json::from_str(RU).unwrap_or(Json::Null)),
        "uk" => T_UK.get_or_init(|| serde_json::from_str(UK).unwrap_or(Json::Null)),
        _ => T_EN.get_or_init(|| serde_json::from_str(EN).unwrap_or(Json::Null)),
    }
}

/// Strings the port needs that the engine did not have (its checkout took the name and
/// phone from payment gates); keys start with `x_`.
const EXTRA: &[(&str, &str, &str, &str)] = &[
    ("x_name", "Enter your name", "Введите ваше имя", "Введіть ваше ім'я"),
    ("x_phone", "Send your phone number (button below) or type it", "Отправьте номер телефона (кнопка ниже) или введите его", "Надішліть номер телефону (кнопка нижче) або введіть його"),
    ("x_share_phone", "Share phone number", "Поделиться номером", "Поділитися номером"),
    ("x_bad_phone", "This does not look like a phone number", "Это не похоже на номер телефона", "Це не схоже на номер телефону"),
    ("x_skip", "Skip", "Пропустить", "Пропустити"),
    ("x_summary", "Your order", "Ваш заказ", "Ваше замовлення"),
    ("x_new_order", "New order %s", "Новый заказ %s", "Нове замовлення %s"),
    ("x_status_changed", "Order %s: status changed to %s", "Заказ %s: статус изменён на %s", "Замовлення %s: статус змінено на %s"),
    ("x_pending", "pending", "ожидает", "очікує"),
    ("x_processing", "processing", "в обработке", "в обробці"),
    ("x_completed", "completed", "выполнен", "виконано"),
    ("x_cancelled", "cancelled", "отменён", "скасовано"),
];

/// Translated string by key; falls back to English, then to the key itself.
pub fn t(lang: &str, key: &str) -> String {
    if let Some((_, en, ru, uk)) = EXTRA.iter().find(|x| x.0 == key) {
        return match lang {
            "ru" => ru,
            "uk" => uk,
            _ => en,
        }
        .to_string();
    }
    table(lang)[key].as_str().or_else(|| table("en")[key].as_str()).unwrap_or(key).to_string()
}

/// Translated string with `%s` placeholders filled in order (sprintf-like, as in the engine).
pub fn tf(lang: &str, key: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = t(lang, key);
    for a in args {
        match rest.find("%s") {
            Some(i) => {
                out.push_str(&rest[..i]);
                out.push_str(a);
                rest = rest[i + 2..].to_string();
            }
            None => break,
        }
    }
    out.push_str(&rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_placeholders() {
        assert_eq!(t("en", "s3"), "Cart");
        assert_eq!(t("ru", "s3"), "Корзина");
        assert_eq!(t("uk", "s3"), "Кошик");
        assert_eq!(t("uk", "x_skip"), "Пропустити");
        assert_eq!(tf("en", "s82", &["2", "5"]), "Items: 2 | Positions: 5");
        assert_eq!(t("xx", "s1"), "Catalog");
        assert_eq!(t("en", "nope"), "nope");
    }
}
