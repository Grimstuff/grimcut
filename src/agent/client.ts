import {
  agentFilePath as kitAgentFilePath,
  liveHealth as kitLiveHealth,
  readLiveAgent as kitReadLiveAgent,
  rpcLive as kitRpcLive,
} from "@grimdeck/kit/agent/client";
import type { AgentOp, AgentResult } from "./protocol";

const GRIMCUT_CLIENT = { service: "grimcut", appDirName: "Grimcut" } as const;

export type AgentFile = { port: number; pid: number };

export function agentFilePath(): string {
  return kitAgentFilePath(GRIMCUT_CLIENT.appDirName, GRIMCUT_CLIENT.service);
}

export function readLiveAgent(): AgentFile | null {
  const info = kitReadLiveAgent(GRIMCUT_CLIENT);
  return info ? { port: info.port, pid: info.pid } : null;
}

export async function rpcLive(
  op: AgentOp,
  args: Record<string, unknown> = {},
): Promise<AgentResult> {
  if (op === "export") {
    const health = await kitLiveHealth(GRIMCUT_CLIENT);
    if (health?.busyOps?.includes("export")) {
      throw new Error("An export is already running in Grimcut. Wait for it to finish before starting another.");
    }
  }
  const timeoutMs = op === "export" ? 300_000 : 120_000;
  const httpTimeoutMs = op === "export" ? 2 * 60 * 60 * 1000 : 150_000;
  const res = await kitRpcLive<AgentOp, unknown>(GRIMCUT_CLIENT, op, args, {
    timeoutMs,
    httpTimeoutMs,
  });
  return res as unknown as AgentResult;
}

export async function liveHealth(): Promise<boolean> {
  return (await kitLiveHealth(GRIMCUT_CLIENT)) !== null;
}
