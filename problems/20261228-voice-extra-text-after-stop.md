# Windows 语音输入停止后额外多出一段文字

## 现象
- **环境**：Windows 11 / Conime IME 1.2.5，Windows TSF 语音输入（`conime-tray` + `conime-voice` + `conime-tsf-impl`）。
- **复现步骤**：连续说话触发 3 秒强制切分并上屏（`SegmentCommit`）后，在切分点之后很短时间（约 300 ms 内）松开停止热键结束录音；或切分后尾部只包含重放的 Overlap 与 300 ms 后录（post-roll）音频。
- **预期结果**：松开热键只结束当前会话，已上屏文字保持不变，不再追加内容。
- **实际结果**：停止识别后突然多出一段文字，内容常为上一段末尾语音的重复识别或噪声幻觉，被当作最终文本插入到已上屏文字之后。

## 排查
- **问题原因**：
  1. Windows 端 3 秒强制切分会在下一段开头保留前一段末尾 400 ms（6400 采样点）的 Overlap。用户松开热键后，`flush_session_stop` 用 `last_voice_end` 决定最终片段范围，而 `last_voice_end` 会被松键后的 300 ms post-roll 中任何高于 RMS 阈值的帧（包括呼吸、环境噪声或尾音）继续向后推，导致 `end > overlap_prefix_len`。
  2. 原逻辑只在 `end <= overlap_prefix_len` 时丢弃尾部；一旦 post-roll 被判为 voiced，就会把「400 ms Overlap + post-roll」作为 `SessionStop` 片段送入 SenseVoice。这段音频中的 Overlap 已经在上一段识别并上屏，SenseVoice 再次识别后产生重复文本或幻觉，`merge_segment_overlap` 仅去除最多 4 个字符，剩余文本经 `Final` 被 TSF 追加到光标处。
  3. 最终空音频哨兵路径会把 `last_committed_text` 作为兜底文本再次执行 `merge_segment_overlap(last_committed, last_committed)`；当上一段文本首尾字符恰好相同时（如「谢谢」），会错误截断兜底文本，导致 TSF 的 `text == voice_last_committed` 去重失效并额外插入字符。
- **代码定位**：
  - `rust/conime-voice/src/segmenter.rs`：`ChunkedAudioAccumulator::flush_session_stop`、`flush_forced_cut`、`maybe_flush`
  - `rust/conime-voice/src/engine.rs`：`run_daemon` 中 `outcome.completed` 的 `flush_session_stop` 调用、`ActiveSession::enqueue_chunk`、`DaemonMsg::SegmentReady` 的 `final_chunk` 分支
  - `rust/conime-voice/src/audio_frontend.rs`：`POST_ROLL_SAMPLES` 与 `VoiceCapturePipeline::push`
  - `rust/conime-tsf-impl/src/lib.rs`：`finish_voice_final` 的最终文本去重与插入
- **问题验证**：
  - 使用 `SimulatedAudio` 注入一段连续中文语音，在 3050 ms（首次 3 秒强制切分之后不久）停止并等待 300 ms post-roll。修复前事件序列为 `SegmentCommit { seq: 0, text: "今天天气非常不错，我们下午" }` 后紧跟 `Final("一起。")`，即停止后多出上一段末尾的重复识别文字。
  - 修复后同一场景不再生成尾部 `SessionStop` 片段，`Final` 回传与 `last_committed_text` 相同的文本，由 TSF 端去重，不再向输入框追加内容；若松键前确有超过 300 ms 的新语音，则仍正常识别并作为最后一段提交。

## 修复
- **修复方案**：
  1. 停止会话时区分「真实新语音」与「post-roll」：新增 `flush_session_stop_with_post_roll(post_roll_samples)`，在判断新音频长度时忽略末尾 post-roll 采样，并要求强制切分后至少存在 `MIN_STOP_TAIL_MS = 300 ms` 的新音频才生成本次最终片段；更短的尾部视为纯 Overlap 残留直接丢弃。
  2. 引擎调用新的停止 flush 方法并传入 `POST_ROLL_SAMPLES`。
  3. 对空 PCM 的最终哨兵文本（本身就是上一段已提交文本的回显），跳过 `merge_segment_overlap`，避免重复去重破坏 `Final` 文本与 TSF 的去重契约。
- **改动文件**：
  - `rust/conime-voice/src/segmenter.rs`：新增 `MIN_STOP_TAIL_MS`、`flush_session_stop_with_post_roll`，并新增 `short_tail_after_forced_cut_is_not_committed_as_extra_segment` 单元测试。
  - `rust/conime-voice/src/engine.rs`：停止路径改用 `flush_session_stop_with_post_roll(POST_ROLL_SAMPLES)`；在 `enqueue_chunk` 与 `SegmentReady` 最终分支中，当文本等于 `last_committed_text` 时跳过 Overlap 合并。
- **边界处理**：
  - 自然停顿（`VadPause`）边界无 Overlap（`overlap_prefix_len == 0`），仍按原有逻辑提交尾部，不受 300 ms 最小尾部限制。
  - 真实尾部超过 300 ms 的最终语句继续完整提交；350 ms 尾部场景测试验证保留 Overlap + 新语音并被识别。
  - 未改动协议、数据结构、Android 端逻辑与用户数据；空音频快速点按丢弃机制未受影响。

## 追加修复：最终哨兵捕获旧分段快照导致重复上一段

### 复现与现象
- 用户实机测试反馈：停止后追加的文字不是 Overlap 短尾，而是**上一段的完整/部分文本**，例如已上屏「……不管你有没有时间，我们都想一起来顾维一下游戏。」后，末尾又多出「不管你有没有时间，我们都想」。
- 该现象与 SenseVoice 队列延迟有关：上一段 `SegmentCommit` 已经排队但尚未回传结果时，用户松开热键进入最终收尾。

### 根因
- 停止时若 `flush_session_stop_with_post_roll` 返回 `None`（例如自然停顿已切走最后一句，当前只剩无语音尾部），引擎会构造空 PCM 最终哨兵，并把**当时**的 `session.last_committed_text` 快照写入 `QueuedChunk.fallback_text`。
- Worker 严格 FIFO：先处理并回传此前排队的 `SegmentCommit`（例如最新一段是 C），随后处理最终哨兵并原样回显旧快照（上一段 B）。引擎将 `Final(B)` 发出，TSF 侧 `voice_last_committed` 已是 C，`B != C`，于是把 B 当作新文本追加到 C 之后。
- 同类问题也存在于最终片段降级路径：`fallback` 在停止瞬间回退到旧的 `last_committed_text` 快照，而降级后在 WorkerDrained 才使用该快照，同样可能重复旧段。

### 修复
- `rust/conime-voice/src/engine.rs`：
  - 空 PCM 最终哨兵不再携带 `last_committed_text` 快照，统一传入空字符串；Worker 对空哨兵返回空文本，由主循环在处理完所有已排队片段后使用**最新**的 `last_committed_text` 生成 `Final`（等于 TSF 最后提交文本时自然去重，不再追加）。
  - 最终片段降级 `fallback` 仅使用当前段的 `last_partial`，不再回退到旧 `last_committed_text` 快照；若当前段无流式预览则保留空文本，最终收尾沿用已更新的最新提交文本。
  - 移除 `QueuedChunk` 中已无用的 `fallback_text` 字段，避免 Worker 回显快照。
  - 新增单元测试 `empty_final_sentinel_does_not_snapshot_stale_committed_text`。

## 验证
- **自动化测试**：
  - `cargo test -p conime-voice --lib`：23 passed（包含新增 `short_tail_after_forced_cut_is_not_committed_as_extra_segment`、`empty_final_sentinel_does_not_snapshot_stale_committed_text` 与既有重叠去重测试）。
  - `cargo test -p conime-voice --test voice_daemon`：6 passed。
  - `cargo check -p conime-tray -p conime-tsf-impl`：编译检查通过。
- **构建与安装**：未重新打包安装；改动位于已编译的 Rust 语音守护进程与 TSF 模块，构建验证通过。
- **人工验证步骤**：
  1. 重新构建并启动 Windows 语音输入，在记事本中连续朗读超过 3 秒触发一次强制切分上屏后立刻松开热键，确认不再额外出现重复尾字。
  2. 连续朗读触发多次 3 秒切分，在切分后继续说完并松开热键，确认最后一句新语音正常上屏且已上屏部分不重复。
  3. 说完后停顿超过 700 ms 触发自然切分再松开热键，确认不会误加空段或噪声文本。
