# 媒体自检片段

`rgbw.mp4` 复制自 Rune 仓库 `crates/rune/tests/fixtures/rgbw.mp4`
（Rune rev `12d3a1cf84400808fc11e4a1e84951d82df16f8c`，MIT License）。

用途：`--scene media` 用内存字节流驱动 `Player`，验证各平台媒体后端能否出画。
该片段只有四个色块，无版权内容。

`silence.m4a` 同样来自 Rune 仓库 `crates/rune/tests/fixtures/silence.m4a`（同一 rev，MIT License）。

用途：`pholix-youtube::audio` 的 AAC-in-MP4 解码 fixture（symphonia `aac` + `isomp4`），
断言采样率/声道数/样本数，不依赖网络与真实 YouTube 音频。

`silence.aac` 由本机 `afconvert -f adts -d aac silence.m4a silence.aac` 生成
（同一份静音素材，Apple 编码器写的是 **MPEG-2 ADTS**，`sync=0xFFF9`）。

用途：真实 ADTS 素材，验证 `pholix-decode` 能识别 MPEG-2 ADTS 并把它规范成 MPEG-4
再解码；也是 `pholix-decode::ts` 的 TS 封装测试素材（PAT/PMT/PES 由测试侧构造）。
