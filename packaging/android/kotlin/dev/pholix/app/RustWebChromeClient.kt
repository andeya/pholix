package dev.pholix.app

import android.webkit.WebChromeClient
import android.webkit.WebView

/** wry 需要的 WebChromeClient 子类；构造函数签名 `(WryActivity)V` 由 wry 的 JNI 调用。 */
class RustWebChromeClient(
    @Suppress("UNUSED_PARAMETER") activity: WryActivity,
) : WebChromeClient() {
    override fun onReceivedTitle(view: WebView?, title: String?) {
        super.onReceivedTitle(view, title)
        handleReceivedTitle(view, title ?: "")
    }

    private external fun handleReceivedTitle(view: WebView?, title: String)
}
