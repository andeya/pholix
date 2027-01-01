# rune-android（vendored Kotlin 宿主补丁）

上游 Rune 的 Android Kotlin 宿主（`crates/rune/android/src/main/java/dev/rune/`，pin `45c8ed1`）的
最小补丁副本，只通过 `rune.toml` 的 `[android] rune_kotlin_dir` 覆盖编译，不修改 Rust 侧。

## 问题

荣耀 X40i（DIO-AN00，Android 12，MediaTek MT6833，Mali-G57）播放 HLS（`.m3u8`）时黑屏闪退：

```
F libc: Fatal signal 6 (SIGABRT) in tid (rune-hls-player)
Abort message: 'JNI DETECTED ERROR IN APPLICATION: non-zero capacity for nullptr pointer: 1
    in call to NewDirectByteBuffer
    from android.media.ImageReader$SurfaceImage$SurfacePlane[] ...nativeCreatePlanes(int, int, long)'
```

`RuneHlsEngine` 用 Java `ImageReader(YUV_420_888)` 取帧，`onImageAvailable` 里访问 `image.planes`
时，该设备 `ImageReader` 的 `lockAsyncYCbCr` 返回 OK 却没有填充 chroma plane
（`dataCb/dataCr = NULL`、`chromaStride = chromaStep = 0`），framework 对每个 plane 调用
`NewDirectByteBuffer(nullptr, 1)`，ART 直接 abort（不可捕获）。同一设备上 MediaCodec 路径使用
Rune 的 `AImageReader(AIMAGE_FORMAT_PRIVATE)` + `AHardwareBuffer`（GPU 采样），已验证正常出画。

## 改动（其余源码与上游 rev 45c8ed1 一致）

- `RuneMediaPlayer.kt`：两处 `RuneHlsEngine(...)` 构造传入 `wakeHandle`；companion 新增
  `createAhbSurface` / `acquireAhbFrame` / `flushAhbFrames` / `releaseAhbFrames` 四个 internal
  包装，转发到已有的 `nativeAhb*` JNI（Rust 侧在 `JniMediaFactory::open` 已按 `wakeHandle`
  注册 AHB 槽位，`pull()` 会优先消费硬件帧，无需改动 Rust）。
- `RuneHlsEngine.kt`：
  - 构造参数新增 `wakeHandle`，新增 `usingAhb` / `ahbSurface` 等状态。
  - `configureImageReaderOnHandler` 优先用 `RuneMediaPlayer.createAhbSurface` 创建
    `AImageReader(PRIVATE)` 的 `Surface` 给 `MediaPlayer`，每 16ms 轮询
    `acquireAhbFrame` 把最新帧写入 AHB 槽位并 `notifyNative`；尺寸变化（ABR 切分辨率）时
    先解绑并释放旧 Surface，再重建。创建失败时回退原 Java `ImageReader(YUV_420_888)` 路径。
  - `executeSeekOnHandler` 时 `flushAhbFrames` 丢弃 seek 前的残留帧；暂停且已收到画面后
    停止轮询，恢复播放/seek 时重新开始（带 90 帧预算，避免暂停态空转）。
  - `releaseResourcesOnWorker` 先释放 `MediaPlayer` 与 `Surface`，再 `releaseAhbFrames` 释放
    AHB 槽位里的 `AImageReader`。

## 验证与限制

- 已验证：荣耀 X40i Android 12 上本地 HLS（真实 1080p H.264 TS 切片）与在线 HLS 流播放正常
  （有画面、进度推进、seek 正常、不崩溃）；本地 `.ts` 走 MediaCodec+AHB 路径保持正常。
- 未验证：`decodeStill`（headless / virtual frame 预览）仍走 Java `ImageReader`，正常 Android
  播放路径不触发；其他厂商设备待回归。

## 何时删除

上游 `RuneHlsEngine` 改用 `AImageReader`/`AHardwareBuffer`（或处理 `ImageReader` 空 plane）后，
删除本目录与 `rune.toml` 的 `rune_kotlin_dir`，并把 vendored Kotlin 同步到新 rev。
