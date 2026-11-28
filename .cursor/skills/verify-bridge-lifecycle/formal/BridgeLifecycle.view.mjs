export const title = "DzsSpeedy Bridge Injection, Shutdown Drain & Takeover";

export const colors = {
  Running: "blue",
  Draining: "orange",
  Exited: "teal",
  Failed: "pink",
};

export const state = (v) => {
  const b =
    v.bridgeA === "running"
      ? "Bridge running"
      : v.bridgeA === "shutting_down"
        ? `Shutting down (${v.shutdownPass})`
        : "Bridge exited";
  const inj =
    v.injPc === "idle"
      ? "no injection"
      : v.injPc === "waiting"
        ? "waiting callback"
        : v.injPc === "pending_monitor"
          ? "pending monitor"
          : v.injPc;
  const sp =
    v.spState === "NONE"
      ? v.spPc === "entered"
        ? "callback entered (no map)"
        : "unloaded"
      : `${v.spState}${v.spCallbackCompleted ? " (done)" : ""}`;
  return `${b} | ${inj} | target: ${sp}`;
};

export const group = (v) => {
  if (v.bridgeA === "exited" && v.spState === "ENABLED") return "Failed";
  if (v.bridgeA === "exited") return "Exited";
  if (v.bridgeA === "shutting_down") return "Draining";
  return "Running";
};

export const step = (action, from, to) => {
  switch (action) {
    case "StartInject":
      return "inject target (install hook)";
    case "TargetHookEnter":
      return "target enters SP_HookProc";
    case "TargetSpInstall":
      return "target creates DzsSpeedy.<pid>";
    case "TargetSpInitializeOk":
      return to.spState === "ENABLED"
        ? "SP_Initialize succeeds -> ENABLED"
        : "SP_Initialize succeeds (kept DISABLED)";
    case "TargetSpInitializeFail":
      return "SP_Initialize fails -> FAILED";
    case "TargetMarkHookCompleted":
      return "target marks hook completed";
    case "WaitObserveComplete":
      return "bridge finishes injection";
    case "WaitObserveFailed":
      return "bridge records init failure";
    case "WaitHandOffToMonitor":
      return "hand off to pending monitor";
    case "MonitorObserveComplete":
      return "monitor finishes injection";
    case "MonitorObserveFailed":
      return "monitor records failure";
    case "MonitorShutdownDisable":
      return "monitor writes DISABLED";
    case "MonitorShutdownGraceExpire":
      return "2s shutdown grace expires";
    case "MonitorPendingDeadlineExpire":
      return "30s pending deadline expires";
    case "StartShutdown":
      return "bridge shutdown starts";
    case "ShutdownFirstDisable":
      return "1st disable pass";
    case "ShutdownDrainComplete":
      return "leases drained";
    case "ShutdownDrainDeadline":
      return "8s drain deadline expires";
    case "ShutdownSecondDisable":
      return "2nd disable pass";
    case "ShutdownExit":
      return "bridge calls exit(0)";
    case "BridgeBStart":
      return "fresh bridge starts";
    case "BridgeBProbeHealth":
      return to.bridgeB === "deferred_exit0"
        ? "fresh bridge sees OK -> defers"
        : "fresh bridge sees shutting-down error";
    case "BridgeBAcquireSingleton":
      return "fresh bridge takes over singleton";
    case "Done":
      return "done";
    default:
      return action;
  }
};
