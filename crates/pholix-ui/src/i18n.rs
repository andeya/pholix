//! 三语目录与语言协商：key 采用 `area.snake_case`，缺省回退源语言 en。

use rune_i18n::I18n;

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

pub use rune_i18n::Key;

/// 全局翻译器；当前语言保存在原子变量中，切换后后续查表立即生效。
pub static I18N: I18n = I18n::new(&CATALOG);

/// 设置页可选的界面语言：空串表示跟随系统。
pub const LANGUAGE_PREFERENCES: [&str; 4] = ["", "zh-Hans", "zh-Hant", "en"];

/// 编译期校验 key：目录里没有的 key 直接编译失败。
#[track_caller]
pub const fn key(name: &str) -> Key {
    Key::named(KEYS, name)
}

/// 当前语言下 `key` 的文案。
#[must_use]
pub fn text(key: Key) -> &'static str {
    I18N.text(key)
}

/// 当前语言下 `key` 的文案，并填充 `{{name}}` 占位符。
#[must_use]
pub fn format(key: Key, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    I18N.format(key, args)
}

/// 把语言偏好（空串=跟随系统，或 locale id）应用到全局翻译器。
pub fn apply_language(preference: &str) -> bool {
    let locale = if preference.is_empty() {
        let languages = rune_i18n::system_languages();
        I18N.negotiate(languages.iter().map(String::as_str))
    } else {
        I18N.find_locale(preference).unwrap_or(0)
    };
    I18N.set_locale(locale)
}

/// 直接切换到指定 locale id；未知 id 返回 `false`。
pub fn set_locale(id: &str) -> bool {
    let Some(locale) = I18N.find_locale(id) else {
        return false;
    };
    I18N.set_locale(locale)
}

/// 在锁内临时切换语言，退出时恢复原语言。
///
/// 语言保存在进程级全局里，并行测试会互相覆盖：切换语言后要断言具体文案的
/// 测试都应走这里，断言才不受其它测试影响。
pub fn with_locale<R>(id: &str, f: impl FnOnce() -> R) -> R {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    struct Restore(&'static str);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = set_locale(self.0);
        }
    }
    let _guard = LOCK.lock().expect("locale lock poisoned");
    let _restore = Restore(current_locale());
    let _ = set_locale(id);
    f()
}

/// 语言偏好对应的显示名：跟随系统用当前语言文案，其余用该语言的自称。
#[must_use]
pub fn language_label(preference: &str) -> String {
    if preference.is_empty() {
        return text(key("language.follow_system")).to_owned();
    }
    I18N.locales()
        .iter()
        .find(|locale| locale.id() == preference)
        .map_or_else(
            || text(key("language.follow_system")).to_owned(),
            |locale| locale.label().to_owned(),
        )
}

/// 在语言偏好列表里循环切换，返回下一个偏好。
#[must_use]
pub fn cycle_language(preference: &str, step: i32) -> &'static str {
    let current = LANGUAGE_PREFERENCES
        .iter()
        .position(|candidate| *candidate == preference)
        .unwrap_or(0);
    let next = (current as i32 + step).rem_euclid(LANGUAGE_PREFERENCES.len() as i32) as usize;
    LANGUAGE_PREFERENCES[next]
}

/// 当前界面语言；用于需要按语言分支的逻辑。
#[must_use]
pub fn current_locale() -> &'static str {
    I18N.info().id()
}

/// 取当前语言文案：key 在编译期校验。
#[macro_export]
macro_rules! t {
    ($name:literal) => {{
        const KEY: $crate::i18n::Key = $crate::i18n::key($name);
        $crate::i18n::I18N.text(KEY)
    }};
}

/// 取当前语言文案并填充 `{{name}}` 占位符：key 在编译期校验。
#[macro_export]
macro_rules! tf {
    ($name:literal, $($arg:expr),+ $(,)?) => {{
        const KEY: $crate::i18n::Key = $crate::i18n::key($name);
        $crate::i18n::I18N.format(KEY, &[$($arg),+])
    }};
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn catalog_switches_locales_and_negotiates() {
        assert!(set_locale("zh-Hans"));
        assert_eq!(text(key("settings.title")), "设置");
        assert_eq!(
            format(key("settings.configured"), &[("host", &"example.com")]),
            "已配置 example.com"
        );
        assert!(set_locale("zh-Hant"));
        assert_eq!(text(key("settings.title")), "設定");
        assert!(set_locale("en"));
        assert_eq!(text(key("settings.title")), "Settings");
        assert!(!set_locale("fr"));
        assert_eq!(current_locale(), "en");

        assert_eq!(cycle_language("", 1), "zh-Hans");
        assert_eq!(cycle_language("zh-Hans", 1), "zh-Hant");
        assert_eq!(cycle_language("zh-Hant", 1), "en");
        assert_eq!(cycle_language("en", 1), "");
        assert_eq!(cycle_language("", -1), "en");
        assert_eq!(language_label("zh-Hans"), "简体中文");
        assert_eq!(language_label("zh-Hant"), "繁體中文");
        assert_eq!(language_label("en"), "English");
        assert_eq!(language_label(""), "Follow system");

        assert!(apply_language("zh-Hant"));
        assert_eq!(current_locale(), "zh-Hant");
        assert!(apply_language("en"));
        assert_eq!(current_locale(), "en");
        let _ = apply_language("fr");
        assert_eq!(current_locale(), "en");
        let _ = apply_language("");
    }
}
