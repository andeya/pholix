# 自有 Kotlin 宿主类由 Rust 侧 JNI 按名字访问（`PholixActivity.current` 静态字段、
# 覆盖层 WebView 方法、native 回调），R8 不得改名或删减。
-keep class dev.pholix.app.** { *; }
