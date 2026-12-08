import { attachAgentBridge } from "@grimdeck/kit/agent/bridge";
import type { AgentResult as KitAgentResult } from "@grimdeck/kit/agent/protocol";
import { dispatchAgent } from "./dispatch";
import type { AgentOp } from "./protocol";
import { storeHost } from "./storeHost";

const seen = new Set<string>();

export function startAgentBridge() {
  const host = storeHost();
  attachAgentBridge<AgentOp>(async (op, args, ctx) => {
    if (!ctx.id || seen.has(ctx.id)) {
      return { ok: false, error: "Duplicate request id" };
    }
    seen.add(ctx.id);
    // Keep memory bounded across long sessions.
    if (seen.size > 500) {
      const oldest = seen.values().next().value;
      if (oldest) seen.delete(oldest);
    }
    // Keep export ops alive even during initial probe/filter setup before FFmpeg ticks.
    const timer =
      op === "export" ? window.setInterval(() => ctx.heartbeat(), 15_000) : null;
    try {
      const result = await dispatchAgent(host, op, args);
      return result as unknown as KitAgentResult;
    } finally {
      if (timer !== null) window.clearInterval(timer);
    }
  });
}
