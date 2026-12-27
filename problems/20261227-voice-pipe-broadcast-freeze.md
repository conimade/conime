# 问题记录：Windows 语音识别持续一会儿后整个语音进程卡死

## 现象
- **环境**：Windows TSF 输入法（Conime v1.2.5），`conime_tray.exe` 承载本地离线语音守护进程，多个宿主应用（记事本、浏览器、编辑器等）加载 `conime_tsf_impl_*.dll`。
- **操作步骤**：开启本地离线语音输入，按住右 Alt 1 秒进入免手持长录音并持续说话；期间曾打开/切换过多个启用 Conime 的宿主应用。
- **预期结果**：按 VAD 停顿（700 ms）或 3 秒滑窗持续切段定稿上屏，胶囊保持「正在聆听…」，再短按热键即可排空并结束会话。
- **实际结果**：说话一段时间后预览与分段上屏全部停止，胶囊卡在「正在聆听…」或「识别中…」；此时再按语音热键无响应，需切走焦点或重启 `conime_tray.exe` 才能恢复。

## 根因
- **核心原因**：命名管道服务端 `PipeServer::broadcast` 在持有 `clients` 互斥锁的情况下，对**所有**已连接的 TSF 宿主客户端执行同步阻塞 `WriteFile`（`PIPE_WAIT`，单端缓冲 8192 字节，无超时）。每个激活过 Conime 的宿主进程都会建立一条常驻连接，而广播包含高频 `LEVEL`（60 ms 一次）与 `Partial` 帧；任何一个宿主进程被挂起、调试、节流或其 IPC 线程停摆导致不再 `poll_events`，其管道缓冲区很快被填满，`WriteFile` 无限期阻塞。持锁 I/O 同时阻塞了新客户端注册与僵死客户端的断开清理（清理路径同样需要 `clients` 锁），形成永久死锁。
- **代码定位**：
  - `rust/conime-voice-protocol/src/lib.rs`：`PipeServer::broadcast`（持 `clients` 锁同步 `WriteFile`）、`PipeServer::start_with_events`（`CreateNamedPipeW` 使用 `PIPE_WAIT`、客户端线程断开后取同一把锁）。
  - `rust/conime-voice/src/engine.rs`：`start_voice_host` 的 `event_sink` 直接调用 `server.broadcast`，因此广播阻塞会冻结 `run_daemon` 主循环：不再排空 `audio_rx`、不再处理 `Command::Stop`、不再切段定稿。
  - `rust/conime-tsf-impl/src/lib.rs:1691`：每个激活的 TSF 宿主创建常驻 `VoiceClient`，服务端无差别广播给全部连接。
  - `rust/conime-tray/src/main.rs`：`low_level_keyboard_proc` 在 `recording == true` 时吞掉短按热键，而 `DaemonSender` 使用无界 channel，发 `Stop` 永远成功，导致卡死后用户无法通过热键恢复。
- **诊断佐证**：新增回归测试 `stalled_client_does_not_block_broadcast_and_is_evicted` 在复现“一个客户端停止读取 + 持续高频广播”时，旧实现会让 `broadcast` 无限阻塞；新实现下连续 76 帧广播与关键帧提交在百毫秒内返回，僵死客户端被剔除且健康客户端继续收到 `Final`。

## 修复
- **修改方案**：
  1. 服务端每个客户端句柄在接入后通过 `SetNamedPipeHandleState(..., PIPE_NOWAIT, ...)` 设为非阻塞写，管道满时 `WriteFile` 立即返回 `ERROR_NO_DATA`，绝不挂起语音守护主循环。
  2. `broadcast` 先短暂获取 `clients` 锁克隆快照，再在**锁外**写管道；`Level`/`Partial` 等时效性帧对慢客户端直接丢弃，关键帧（`State`/`SegmentCommit`/`Final`/`Error`）仅给 20 ms 有界重试，仍失败则标记并剔除该客户端，让其读取线程关闭句柄，TSF 端自动重连。
  3. 客户端条目增加 `stale: Arc<AtomicBool>`，由广播线程标记、客户端读取线程执行 `CloseHandle` 与注销，避免跨线程关闭句柄的生命周期竞态。
  4. `run_daemon` 每轮最多消费 `MAX_AUDIO_BATCH = 32` 个音频块，限制单次 tick 耗时，保证控制消息与广播及时响应且不丢弃音频样本。
- **代码变更**：
  - `rust/conime-voice-protocol/src/lib.rs`：新增 `ClientEntry`、`is_critical_event`、`write_frame`；`start_with_events` 设置 `PIPE_NOWAIT` 并检查 `stale`；重写 `broadcast`；新增 `stalled_client_does_not_block_broadcast_and_is_evicted` 单测。
  - `rust/conime-voice/src/engine.rs`：新增 `MAX_AUDIO_BATCH` 并将 `audio_rx.try_recv()` 循环限制为每 tick 最多 32 块。
- **边界处理**：线协议（`encode_event`/`decode_event`/`PROTOCOL_VERSION`）完全不变，旧客户端兼容；健康客户端不受慢客户端影响；客户端短暂繁忙时关键帧有 20 ms 宽限，不会误剔除；客户端被剔除后 `VoiceClient::run_transport` 检测到 `PollResult::Closed` 会自动重连；音频不再按批次无上限一次性排空，但所有采样仍按序处理，不丢首字。

## 本机验证
- **自动化测试**：
  - `cargo test -p conime-voice-protocol -p conime-voice`：33 passed（协议 6、语音核心 21 + 集成 6），0 failed。
  - `powershell -NoProfile -ExecutionPolicy Bypass -File windows/build.ps1 -Test`：全 workspace 测试全绿，`engine_tests: all checks passed`、`com_smoke: all checks passed`。
- **构建与部署**：`cargo check --workspace` 与 `windows/build.ps1 -Test` 均成功编译 `conime_tray.exe` / `conime_tsf_impl_*.dll`（仅存在 `conime-win-tests/src/engine_tests.rs:2046` 原有 `unused_mut` 警告）。
- **手动验证场景**：
  1. 打开多个曾启用 Conime 的宿主后长按右 Alt 持续说话，确认每隔约 3 秒分段上屏，胶囊显示累计已上屏字数，不再中途卡死。
  2. 卡住风险场景：挂起/调试其中一个宿主进程后继续说话，确认其余宿主仍可正常上屏，恢复挂起宿主后其自动重连；短按热键可正常结束并排空最后一段。
  3. 200 ms 内短按误触丢弃、失焦取消与简繁四模式输出回归保持不变。
