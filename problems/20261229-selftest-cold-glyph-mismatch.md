# 问题记录：Android SelfTestActivity 在字形预热完成前出现候选数量差分误报

## 作者
  - DeepSeek（opencode）

## 现象
- **环境**：OnePlus GM1910 / Android 12 / Debug APK。
- **操作步骤**：安装新 Debug APK 后立即执行 `adb shell am start -n com.conime.ime/.SelfTestActivity`。
- **预期结果**：74,394 项差分检查全部通过，`failures=0`。
- **实际结果**：首次启动时 SIMPLIFIED 模式前若干前缀出现候选数量不一致，如 `ㄅ` expected=1250 actual=2002、`ㄆ` expected=930 actual=1418，最终 7 项失败。

## 根因
- **核心原因**：T-PERF-04 引入冷启动按需字形过滤：在 `GlyphCache.isPrewarmComplete()` 为 false 时，`ZhuyinEngine.candidates()` 只同步过滤候选条前 10 项，剩余候选延后由展开面板/翻页按需调用 `filterGlyphs()` 过滤。差分测试直接比较 `native.candidates()` 与旧引擎全量过滤结果，在预热尚未完成（后台线程启动前还有 600 ms 延迟）时把未过滤尾段误判为差异。
- **代码定位**：`app/src/debug/java/com/conime/ime/SelfTestActivity.kt` 的 `testZhuyinPrefixes()` 与 `app/src/main/java/com/conime/ime/input/ZhuyinEngine.kt` 的 `candidates()` / `filterGlyphs()`。
- **诊断佐证**：失败仅出现在自测刚开始的前 2 个前缀附近，预热完成后其余 1,455 个前缀全部一致；差异表现为 `actual` 数量更大且前 8 项相同。

## 修复
- **修改方案**：差分测试对 `native.candidates(prefix)` 的完整结果再调用 `native.filterGlyphs(raw, 0, raw.size)`，按冷启动完成按需过滤后的最终候选集与旧引擎比较。
- **代码变更**：
```kotlin
val rawActual = native.candidates(prefix)
val actual = native.filterGlyphs(rawActual, 0, rawActual.size) ?: rawActual
if (expected != actual) { ... }
```
- **边界处理**：预热完成后 `candidates()` 已完全过滤，`filterGlyphs()` 返回 null 时回退原列表，不改变生产路径的懒过滤行为。

## 本机验证
- **自动化测试**：`.\gradlew.bat assembleDebug` 与 `.\gradlew.bat testDebugUnitTest` 通过；`adb install -r` 后 `SelfTestActivity` 输出 `done checks=74394 failures=0 ms=5533.1`。
- **构建与部署**：Debug APK 已重新安装到 OnePlus GM1910。
- **手动验证场景**：
  1. 冷启动立即运行自测：0 差异。
  2. 四模式注音前缀、简繁转换、英文前缀、语音分段与强制切分全部通过。
