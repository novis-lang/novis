// The agents a project may name as `[agent] adapter`, each with its adapter.

import type { Agent } from "../goal/config.ts";
import type { AgentAdapter } from "./adapter.ts";
import { Claude } from "./claude.ts";
import { Codex, modelProblem } from "./codex.ts";

/** The names `[agent] adapter` takes. */
export const ADAPTERS = ["claude", "codex"] as const;

/** The adapter `agent` names. Throws when there is none, or when it cannot run the model beside it. */
export function adapterOf(agent: Agent): AgentAdapter {
  if (agent.adapter === "claude") return new Claude();
  if (agent.adapter !== "codex") throw new Error(`[agent] adapter is "${agent.adapter}". It takes ${ADAPTERS.join(" or ")}`);
  const problem = modelProblem(agent.model);
  if (problem !== null) throw new Error(problem);
  return new Codex();
}
