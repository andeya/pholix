package dev.pholix.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.media.session.MediaController
import android.media.session.PlaybackState
import android.os.Build
import android.os.IBinder
import dev.rune.RuneMediaSession

/**
 * 后台播放前台服务：Android 8+ 应用退到后台后，只有前台 `mediaPlayback` 服务能保住进程与音频。
 *
 * 通知使用 `Notification.MediaStyle` 绑定 Rune 的 `RuneMediaSession` token，锁屏/通知栏的
 * 播放、暂停、上一集/下一集由 MediaSession 回调走 Rune 的媒体命令通道；通知上的播放/暂停
 * 按钮经 [MediaController] 发同一条命令，不直接持有播放器状态。
 */
class PholixPlaybackService : Service() {
    private var title: String = "Pholix"
    private var text: String = ""
    private var playing: Boolean = true

    override fun onCreate() {
        super.onCreate()
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_ID,
                "播放控制",
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                description = "后台播放时的媒体控制通知"
                setShowBadge(false)
            },
        )
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_TOGGLE -> {
                togglePlayback()
                return START_NOT_STICKY
            }
            ACTION_UPDATE -> {
                title = intent.getStringExtra(EXTRA_TITLE) ?: "Pholix"
                text = intent.getStringExtra(EXTRA_TEXT) ?: ""
                playing = intent.getBooleanExtra(EXTRA_PLAYING, true)
                publish()
            }
            else -> publish()
        }
        return START_NOT_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun publish() {
        val notification = buildNotification()
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
            )
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    private fun buildNotification(): Notification {
        val launch = PendingIntent.getActivity(
            this,
            0,
            packageManager.getLaunchIntentForPackage(packageName)
                ?: Intent(this, PholixActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val builder = Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentTitle(title)
            .setContentText(text)
            .setContentIntent(launch)
            .setCategory(Notification.CATEGORY_TRANSPORT)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setShowWhen(false)
            .setOngoing(playing)
        val toggleIntent = PendingIntent.getService(
            this,
            1,
            Intent(this, PholixPlaybackService::class.java).setAction(ACTION_TOGGLE),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val toggleIcon = if (playing) {
            android.R.drawable.ic_media_pause
        } else {
            android.R.drawable.ic_media_play
        }
        val toggleLabel = if (playing) "暂停" else "播放"
        builder.addAction(
            Notification.Action.Builder(
                Icon.createWithResource(this, toggleIcon),
                toggleLabel,
                toggleIntent,
            ).build(),
        )
        val token = RuneMediaSession.activeToken()
        if (token != null) {
            builder.setStyle(
                Notification.MediaStyle()
                    .setMediaSession(token)
                    .setShowActionsInCompactView(0),
            )
        }
        return builder.build()
    }

    private fun togglePlayback() {
        val token = RuneMediaSession.activeToken() ?: return
        val controller = MediaController(this, token)
        val state = controller.playbackState?.state
        val controls = controller.transportControls
        if (state == PlaybackState.STATE_PLAYING) {
            controls.pause()
        } else {
            controls.play()
        }
    }

    companion object {
        const val ACTION_UPDATE = "dev.pholix.app.action.PLAYBACK_UPDATE"
        const val ACTION_TOGGLE = "dev.pholix.app.action.PLAYBACK_TOGGLE"
        const val EXTRA_TITLE = "title"
        const val EXTRA_TEXT = "text"
        const val EXTRA_PLAYING = "playing"
        private const val CHANNEL_ID = "pholix_playback"
        private const val NOTIFICATION_ID = 4201
    }
}
