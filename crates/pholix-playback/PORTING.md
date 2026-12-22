# pholix-playback 移植说明

## 来源

| TV 文件 | Rust | 状态 |
| --- | --- | --- |
| `bean/SkipSegment.java` | `skip::Segment::from_model` | 完成 |
| `playback/vod/VodSkipPolicy.java` | `skip::{active, resume_position, Segment::contains}` | 部分（不含开关设置） |
| `playback/vod/VodFallbackPolicy.java` | `fallback::FallbackState` | 决策部分；网络搜索与宿主 UI 未接 |
| `playback/vod/VerificationRetryPolicy.java` | `fallback::VerificationRetry` | 完成 |

## 行为清单

1. 类型只认 `opening` / `middle` / `ending`；`start` 缺失或为负即无效。
2. 有 `end` 时必须 `end > start`；无 `end` 时只有 `ending` 且 `start > 0` 有效（到片尾）。
3. `contains` 为 `[start, end)`；无 `end` 时一直到达片尾。
4. `resume_position` 复刻「片头从 0 开始且覆盖续播点则跳到片头末尾」。
5. 播放页每 0.5s 检查命中区间，seek 到区间终点；`ending` 无终点时 seek 到总时长，交给片尾自动下一集。

## 回退策略

1. `next_line` 从当前线路之后取第一条有剧集的线路，并互斥选中；没有选中线路时下标按 0 计算（TV `getFlagPosition`）。
2. 标准 TV 只跳过缺 NewPipe 的空线路；Rust 版本跳过所有空线路，属于有意差异。
3. `set_search`/`set_search_items`：过滤当前片、失败片；自动回退要求片名完全相等，手动回退只要求包含关键字。
4. `take_next_source` 取走首个源、关闭「自动选首源」并把当前片记入失败集合。
5. `VerificationRetry` 对同一站点+剧集只放行一次，切换后重新放行。

## 未移植

- `History.opening/ending` 的自动跳过开关（TV `History.isAutoSkip`）；当前命中即跳过，没有每段开关。
- 片头/片尾按钮与手动跳过 UI。
