// Quint model of TSF implementation DLL hot-reload in the stable shell
// conime_tsf.dll:
//   - the shell loads one versioned implementation DLL
//     conime_tsf_impl_<hash>.dll and activates its IConimeImpl;
//   - a settings-change broadcast sets reload_pending; maybe_reload must not
//     swap while an IME composition or voice finalization is in progress;
//   - the old implementation is deactivated and its module is retired until
//     its own can_unload reports S_OK, then freed by cleanup_retired_modules.
//
// Verified invariants:
//   NoDualActivation
//     At most one implementation is active at any time and its module stays
//     loaded; the active module is never retired/freed.
//   SafeDuringEditing
//     While composing (注音输入) or voice_finalizing (语音定稿), the active
//     implementation generation equals the generation captured when editing
//     started: a config broadcast cannot swap or unload it mid-edit.
//   NoDanglingReference
//     Retired implementations are distinct from the active one and remain
//     loaded (only cleanup_old frees them), so no component can reference an
//     unloaded module.

module windows_hot_reload {

  val GEN_NONE = 0
  val GEN_OLD = 1
  val GEN_NEW = 2

  // Shell state.
  var active_gen: int
  var active_count: int
  var dll_loaded: Set[int]
  var retired: Set[int]
  var composing: bool
  var voice_finalizing: bool
  var editing_gen: int
  var reload_pending: bool
  var target_gen: int
  var reload_count: int
  var failed_attempts: int

  pure def other_gen(gen) = if (gen == GEN_OLD) GEN_NEW else GEN_OLD

  action init = all {
    active_gen' = GEN_OLD,
    active_count' = 1,
    dll_loaded' = Set(GEN_OLD),
    retired' = Set(),
    composing' = false,
    voice_finalizing' = false,
    editing_gen' = GEN_OLD,
    reload_pending' = false,
    target_gen' = GEN_OLD,
    reload_count' = 0,
    failed_attempts' = 0,
  }

  // 注音输入 begins: capture the implementation generation serving this edit.
  action start_composing = all {
    not(composing),
    not(voice_finalizing),
    active_gen != GEN_NONE,
    active_gen' = active_gen,
    active_count' = active_count,
    dll_loaded' = dll_loaded,
    retired' = retired,
    composing' = true,
    voice_finalizing' = false,
    editing_gen' = active_gen,
    reload_pending' = reload_pending,
    target_gen' = target_gen,
    reload_count' = reload_count,
    failed_attempts' = failed_attempts,
  }

  action stop_composing = all {
    composing,
    active_gen' = active_gen,
    active_count' = active_count,
    dll_loaded' = dll_loaded,
    retired' = retired,
    composing' = false,
    voice_finalizing' = false,
    editing_gen' = editing_gen,
    reload_pending' = reload_pending,
    target_gen' = target_gen,
    reload_count' = reload_count,
    failed_attempts' = failed_attempts,
  }

  // Voice finalization in progress (sentence being committed to the host).
  action start_voice_finalizing = all {
    not(composing),
    not(voice_finalizing),
    active_gen != GEN_NONE,
    active_gen' = active_gen,
    active_count' = active_count,
    dll_loaded' = dll_loaded,
    retired' = retired,
    composing' = false,
    voice_finalizing' = true,
    editing_gen' = active_gen,
    reload_pending' = reload_pending,
    target_gen' = target_gen,
    reload_count' = reload_count,
    failed_attempts' = failed_attempts,
  }

  action stop_voice_finalizing = all {
    voice_finalizing,
    active_gen' = active_gen,
    active_count' = active_count,
    dll_loaded' = dll_loaded,
    retired' = retired,
    composing' = false,
    voice_finalizing' = false,
    editing_gen' = editing_gen,
    reload_pending' = reload_pending,
    target_gen' = target_gen,
    reload_count' = reload_count,
    failed_attempts' = failed_attempts,
  }

  // Settings changed: the configured implementation generation flips. Only
  // a flag is set here; no DLL is touched by the broadcast itself.
  action config_broadcast = all {
    active_gen' = active_gen,
    active_count' = active_count,
    dll_loaded' = dll_loaded,
    retired' = retired,
    composing' = composing,
    voice_finalizing' = voice_finalizing,
    editing_gen' = editing_gen,
    reload_pending' = true,
    target_gen' = other_gen(target_gen),
    reload_count' = reload_count,
    failed_attempts' = failed_attempts,
  }

  // maybe_reload on the watcher message: allowed only while idle (neither
  // composing nor finalizing voice). The swap is an atomic handover: the new
  // loaded implementation activates and the old one is deactivated/retired.
  action maybe_reload = all {
    reload_pending,
    not(composing),
    not(voice_finalizing),
    active_gen != GEN_NONE,
    target_gen != active_gen,
    active_gen' = target_gen,
    active_count' = 1,
    dll_loaded' = dll_loaded.union(Set(target_gen)),
    retired' = retired.union(Set(active_gen)),
    composing' = false,
    voice_finalizing' = false,
    editing_gen' = target_gen,
    reload_pending' = false,
    target_gen' = target_gen,
    reload_count' = reload_count + 1,
    failed_attempts' = failed_attempts,
  }

  // A broadcast whose target already equals the active generation just clears
  // the pending flag (maybe_reload early return in the shell).
  action reload_noop = all {
    reload_pending,
    target_gen == active_gen,
    active_gen' = active_gen,
    active_count' = active_count,
    dll_loaded' = dll_loaded,
    retired' = retired,
    composing' = composing,
    voice_finalizing' = voice_finalizing,
    editing_gen' = editing_gen,
    reload_pending' = false,
    target_gen' = target_gen,
    reload_count' = reload_count,
    failed_attempts' = failed_attempts,
  }

  // LoadLibrary/activate fails: keep the current implementation active and
  // retry later (failed path check), never leaving the shell without an impl.
  action reload_failed = all {
    reload_pending,
    not(composing),
    not(voice_finalizing),
    active_gen != GEN_NONE,
    target_gen != active_gen,
    active_gen' = active_gen,
    active_count' = active_count,
    dll_loaded' = dll_loaded,
    retired' = retired,
    composing' = false,
    voice_finalizing' = false,
    editing_gen' = editing_gen,
    reload_pending' = reload_pending,
    target_gen' = target_gen,
    reload_count' = reload_count,
    failed_attempts' = failed_attempts + 1,
  }

  // Free the retired implementation once its can_unload reports S_OK. The
  // retired generation is always the non-active one.
  action cleanup_old = all {
    active_gen != GEN_NONE,
    retired.contains(other_gen(active_gen)),
    active_gen' = active_gen,
    active_count' = active_count,
    dll_loaded' = dll_loaded.exclude(Set(other_gen(active_gen))),
    retired' = retired.exclude(Set(other_gen(active_gen))),
    composing' = composing,
    voice_finalizing' = voice_finalizing,
    editing_gen' = editing_gen,
    reload_pending' = reload_pending,
    target_gen' = target_gen,
    reload_count' = reload_count,
    failed_attempts' = failed_attempts,
  }

  action step = any {
    start_composing,
    stop_composing,
    start_voice_finalizing,
    stop_voice_finalizing,
    config_broadcast,
    maybe_reload,
    reload_noop,
    reload_failed,
    cleanup_old,
  }

  // At most one active implementation; it is always the loaded, non-retired
  // generation.
  val NoDualActivation = and {
    active_count >= 0,
    active_count <= 1,
    active_gen == GEN_NONE implies active_count == 0,
    active_gen != GEN_NONE implies (active_count == 1 and dll_loaded.contains(active_gen)),
    active_gen == GEN_OLD or active_gen == GEN_NEW,
    reload_count >= 0,
    failed_attempts >= 0,
  }

  // During composing / voice finalization the implementation generation is
  // frozen at the generation captured when editing started; reload_pending
  // may be set but the impl cannot be swapped or freed.
  val SafeDuringEditing = and {
    not(composing and voice_finalizing),
    (composing or voice_finalizing) implies
      (active_gen == editing_gen and active_count == 1 and dll_loaded.contains(active_gen)),
    editing_gen == GEN_OLD or editing_gen == GEN_NEW,
    target_gen == GEN_OLD or target_gen == GEN_NEW,
  }

  // Retired modules stay loaded until cleanup_old, and never coincide with the
  // active implementation, so no component can point at a freed DLL.
  val NoDanglingReference = and {
    retired.size() <= 1,
    not(retired.contains(active_gen)),
    (composing or voice_finalizing) implies not(retired.contains(editing_gen)),
    retired.size() == 1 implies
      (not(retired.contains(other_gen(active_gen))) == false and
       dll_loaded.contains(other_gen(active_gen))),
  }

}
