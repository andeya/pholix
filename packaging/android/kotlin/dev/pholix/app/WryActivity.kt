package dev.pholix.app

/**
 * wry Android 通道的宿主标记。
 *
 * wry 的 JNI 构造 `RustWebChromeClient` 时把当前 Activity 当作 `WryActivity` 传入；
 * 这里用接口而不是抽象类，让 [PholixActivity] 继续继承 Rune 的 `dev.rune.RuneActivity`。
 */
interface WryActivity
