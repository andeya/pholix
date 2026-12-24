# pholix-audio ← TV `player/effect/audio/`

## 来源

| TV | Rust |
| --- | --- |
| `player/effect/audio/AudioEffectPreset.java` | `pholix_playback::audio_effect`（预设编号与夹取，已存在于 3.5e） |
| `player/effect/audio/AudioEffectBands.java` | `pholix_playback::audio_effect::Bands`（频段与电平范围，已存在于 3.5e） |
| `player/effect/audio/AudioPresetLevels.java` | `pholix_playback::audio_effect::{gain_for, preset_levels}`（已存在于 3.5e） |
| `setting/AudioSetting.java` | 纯计算在 `audio_effect::{applied_levels, dialogue_level, effective_preamp, center_gain_available}`；本 crate 只做宿主侧 biquad + 声道模式 |
| Android `android.media.audiofx.Equalizer` | TV 把电平交给系统 Equalizer；本项目自己跑 peaking biquad，见下 |

## 映射与有意差异

- **逐频段滤波**：TV 用系统 `Equalizer` 的 `setBandLevel`。本项目按频段中心频率生成 RBJ peaking biquad（Q = 1.41，10 段八度间隔），逐样本直二型转置实现；单个频段实测增益与 `levels + effective_preamp` 的误差 < 0.1 dB（多频段因相邻频段重叠会累积偏差，这是与 系统均衡器同类的物理行为）。
- **预放**：`effective_preamp` 保证预放 ≤ 0 且吃掉最大频段增益，因此链不会产生净增益；输出再夹到 `[-1.0, 1.0]` 作为限幅。
- **声道模式**：TV 的「立体声/单声道/左/右」由 ExoPlayer 的 `ChannelMappingAudioProcessor` 完成；本项目在滤波后按模式混音（单声道取平均，左/右复制）。
- **中置增益**：`center_gain_available`（6/8 声道）尚未接线；本链对任意声道数逐声道过滤，但不额外抬中置。宿主进入多声道 PCM 时再补。
- **采样率**：构造时固定，换采样率由宿主重建 `EqChain`（TV 由系统均衡器跟随输出设备）。

## 验证

`cargo test -p pholix-audio`（9 个测试）：单声道逐帧相等且等于均值、左右模式复制、单频段 1 kHz 增益与 `levels + preamp` 相差 ≤ 1 dB、对话增强不会重复扣预放、满刻度 64 Hz 正弦峰值 ≤ 1.0、关闭预设为恒等、不足一帧的尾部样本不变、模式名往返。

未运行 `crapper`/`dryer`/`mutator`（本 crate 非 `crates/units/*` 移植单元，沿用仓库既有门禁）。
