package dev.pholix.app

import android.Manifest
import android.app.PictureInPictureParams
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.util.Rational
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.FrameLayout
import dev.rune.RuneActivity

/**
 * Pholix 的 Android 入口：在 Rune 的 [RuneActivity] 之上加一层覆盖容器。
 *
 * wry 创建 WebView 后会调用 `activity.setContentView(webview)`；这里拦下这种调用，
 * 把 [RustWebView] 叠到 Rune 视图上方，而不是替换掉 `RuneView`。覆盖层默认隐藏，
 * 由 Rust 侧在加载页面时显示、关闭会话时销毁。
 */
class PholixActivity : RuneActivity(), WryActivity {
    private var overlayRoot: FrameLayout? = null
    private var overlayView: RustWebView? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        current = this
    }

    override fun onDestroy() {
        if (current === this) {
            current = null
        }
        super.onDestroy()
    }

    override fun setContentView(view: View?) {
        if (view is RustWebView) {
            attachWebView(view)
            return
        }
        val container = FrameLayout(this)
        overlayRoot = container
        if (view != null) {
            container.addView(
                view,
                FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT,
                ),
            )
        }
        super.setContentView(container)
    }

    private fun attachWebView(webView: RustWebView) {
        val container = overlayRoot
        if (container == null) {
            super.setContentView(webView)
            return
        }
        val previous = overlayView
        if (previous != null && previous !== webView) {
            previous.destroyOverlay()
        }
        overlayView = webView
        container.addView(
            webView,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        webView.visibility = View.GONE
    }

    @Volatile
    private var enteringPip = false
    @Volatile
    private var inPip = false

    /** PiP 期间 Activity 仍处于 paused 状态，但浮窗必须继续出帧：跳过 RuneView.onPause。 */
    override fun keepRenderingWhilePaused(): Boolean = enteringPip || inPip

    override fun onPictureInPictureModeChanged(
        isInPictureInPictureMode: Boolean,
        newConfig: Configuration,
    ) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        inPip = isInPictureInPictureMode
        if (!isInPictureInPictureMode) {
            enteringPip = false
        }
    }

    /** 进入系统画中画（Android 8+）；[width]/[height] 为视频原始尺寸，用来定浮窗宽高比。 */
    fun enterPip(width: Int, height: Int): Boolean {
        val params = PictureInPictureParams.Builder()
            .setAspectRatio(pipAspectRatio(width, height))
            .build()
        enteringPip = true
        val entered = try {
            enterPictureInPictureMode(params)
        } catch (_: Throwable) {
            false
        }
        if (!entered) {
            enteringPip = false
        }
        return entered
    }

    /** 退出画中画：把本 Activity 带回前台，系统随之收起浮窗。 */
    fun exitPip() {
        startActivity(
            Intent(this, PholixActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_REORDER_TO_FRONT),
        )
    }

    /** 当前是否在画中画浮窗中。 */
    fun inPictureInPicture(): Boolean = inPip || isInPictureInPictureMode

    /** Android 只接受 1:2.39 ～ 2.39:1 之间的浮窗宽高比，超出时夹到边界。 */
    /**
     * 画中画浮窗的宽高比。
     *
     * 系统按这个比例在可用空间里取最大浮窗：超宽片源（2.39:1）会让浮窗被压得很扁、
     * 看起来比屏幕小一圈。统一收到 16:9，浮窗宽度就接近竖屏宽（片源两侧留黑边），
     * 这也是主流播放器画中画的实际观感。
     */
    private fun pipAspectRatio(width: Int, height: Int): Rational {
        if (width <= 0 || height <= 0) return Rational(16, 9)
        val ratio = width.toFloat() / height.toFloat()
        if (ratio >= 1.6f) return Rational(16, 9)
        if (ratio <= 1.0f) return Rational(1, 1)
        return Rational(width, height)
    }

    @Volatile
    private var keepPlayingInBackground = false
    private var askedNotificationPermission = false

    /** Rune 在 onStop 时会暂停所有播放器；播放页持有播放器时置 true 跳过这次暂停。 */
    override fun keepMediaPlayingInBackground(): Boolean = keepPlayingInBackground

    /** Rust 侧同步：是否让播放器在 Activity 进入后台后继续出声。 */
    fun setKeepPlayingInBackground(enabled: Boolean) {
        keepPlayingInBackground = enabled
    }

    /** 启动/更新后台播放通知（前台 mediaPlayback 服务）；可从任意线程调用。 */
    fun showPlaybackNotification(title: String, text: String, playing: Boolean) {
        val intent = Intent(this, PholixPlaybackService::class.java)
            .setAction(PholixPlaybackService.ACTION_UPDATE)
            .putExtra(PholixPlaybackService.EXTRA_TITLE, title)
            .putExtra(PholixPlaybackService.EXTRA_TEXT, text)
            .putExtra(PholixPlaybackService.EXTRA_PLAYING, playing)
        startForegroundService(intent)
        requestNotificationPermissionOnce()
    }

    /** 停止前台播放服务并移除通知。 */
    fun hidePlaybackNotification() {
        stopService(Intent(this, PholixPlaybackService::class.java))
    }

    /** Android 13+ 需要运行时通知权限，通知栏才会显示媒体控制；每个进程只询问一次。 */
    private fun requestNotificationPermissionOnce() {
        if (Build.VERSION.SDK_INT < 33 || askedNotificationPermission) return
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) ==
            PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        askedNotificationPermission = true
        runOnUiThread {
            if (Build.VERSION.SDK_INT >= 33 &&
                checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) !=
                PackageManager.PERMISSION_GRANTED
            ) {
                requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 4217)
            }
        }
    }

    /** 系统当前屏幕亮度（0..1），读 Settings.System.SCREEN_BRIGHTNESS（0..255）。 */
    fun systemBrightness(): Float {
        val raw = android.provider.Settings.System.getInt(
            contentResolver,
            android.provider.Settings.System.SCREEN_BRIGHTNESS,
            128,
        )
        return raw.coerceIn(0, 255) / 255f
    }

    /** 把本应用窗口亮度覆盖为 [level]（0..1）；[level] 小于 0 清除覆盖，回到系统亮度。 */
    fun applyWindowBrightness(level: Float) {
        runOnUiThread {
            val attributes = window.attributes
            attributes.screenBrightness = if (level < 0f) {
                WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
            } else {
                level.coerceIn(0.01f, 1f)
            }
            window.attributes = attributes
        }
    }

    /** 系统当前媒体音量（0..1）。 */
    fun systemVolume(): Float {
        val audio = getSystemService(AudioManager::class.java)
        val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        if (max <= 0) return 1f
        return audio.getStreamVolume(AudioManager.STREAM_MUSIC).toFloat() / max
    }

    /** 把系统媒体音量设为 [level]（0..1），不弹系统音量条。 */
    fun applySystemVolume(level: Float) {
        val audio = getSystemService(AudioManager::class.java)
        val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        if (max <= 0) return
        val index = Math.round(level.coerceIn(0f, 1f) * max)
        audio.setStreamVolume(AudioManager.STREAM_MUSIC, index, 0)
    }

    /** wry 的 JNI 通过这个方法按类名找宿主类（RustWebView / Ipc / ...）。 */
    fun getAppClass(name: String): Class<*> = Class.forName(name, true, classLoader)

    /** wry 创建 WebView 后的回调；真正的挂载在 [setContentView] 里完成。 */
    fun setWebView(webView: RustWebView) {
        overlayView = webView
    }

    companion object {
        /** 当前 Activity；Rust 侧通过 JNI 读取它初始化 wry 的 Android 通道。 */
        @JvmField
        var current: PholixActivity? = null
    }
}
