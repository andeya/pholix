# pholix-playback 移植说明

## 来源

| TV 文件 | Rust | 状态 |
| --- | --- | --- |
| `bean/SkipSegment.java` | `skip::Segment::from_model` | 完成 |
| `playback/vod/VodSkipPolicy.java` | `skip::{active, resume_position, Segment::contains}` | 部分（不含开关设置） |

## 行为清单

1. 类型只认 `opening` / `middle` / `ending`；`start` 缺失或为负即无效。
2. 有 `end` 时必须 `end > start`；无 `end` 时只有 `ending` 且 `start > 0` 有效（到片尾）。
3. `contains` 为 `[start, end)`；无 `end` 时一直到达片尾。
4. `resume_position` 复刻「片头从 0 开始且覆盖续播点则跳到片头末尾」。
5. 播放页每 0.5s 检查命中区间，seek 到区间终点；`ending` 无终点时 seek 到总时长，交给片尾自动下一集。

## 未移植

- `History.opening/ending` 的自动跳过开关（TV `History.isAutoSkip`）；当前命中即跳过，没有每段开关。
- 片头/片尾按钮与手动跳过 UI。
