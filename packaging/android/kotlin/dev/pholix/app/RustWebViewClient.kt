package dev.pholix.app

import android.content.Context
import android.graphics.Bitmap
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient

/** 导航拦截与页面事件转发到 Rust；`shouldOverride` 返回 true 时阻止导航。 */
class RustWebViewClient(
    @Suppress("UNUSED_PARAMETER") context: Context,
) : WebViewClient() {
    var currentUrl: String = "about:blank"

    override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
        val url = request?.url?.toString() ?: return false
        return shouldOverride(url)
    }

    override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {
        currentUrl = url ?: "about:blank"
        onPageLoading(currentUrl)
    }

    override fun onPageFinished(view: WebView?, url: String?) {
        onPageLoaded(url ?: currentUrl)
    }

    private external fun shouldOverride(url: String): Boolean
    private external fun onPageLoading(url: String)
    private external fun onPageLoaded(url: String)
}
