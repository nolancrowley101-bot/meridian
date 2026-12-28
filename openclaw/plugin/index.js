// Connects OpenClaw to Meridian. OpenClaw's agents get Meridian's tools, and every use is carried out by Meridian's agent
// service: inside the task's closed room, after its permission checks, and written to the record the user sees.
import net from "node:net";
import fs from "node:fs";

const SOCKET = process.env.MERIDIAN_TOOLS || "/run/meridian/tools.sock";
// The agent service writes this list, with the manifest that names the same tools, each time it starts OpenClaw
const TOOLS = JSON.parse(fs.readFileSync(new URL("./tools.json", import.meta.url), "utf8"));

/** One request to the agent service, answered with one line. Hanging up withdraws it. */
function ask(q, signal) {
  return new Promise((done, fail) => {
    const s = net.connect(SOCKET), parts = [];
    const stop = () => { s.destroy(); fail(signal?.reason instanceof Error ? signal.reason : new Error("Stopped.")); };
    if (signal?.aborted) return stop();
    signal?.addEventListener("abort", stop, { once: true });
    s.on("connect", () => s.write(JSON.stringify(q) + "\n"));
    s.on("data", (b) => {
      const n = b.indexOf(10); parts.push(n < 0 ? b : b.subarray(0, n)); if (n < 0) return;
      signal?.removeEventListener("abort", stop); s.destroy();
      try { const a = JSON.parse(Buffer.concat(parts).toString("utf8")); a.error ? fail(new Error(a.error)) : done(a); } catch (e) { fail(e); }
    });
    s.on("error", () => fail(new Error("Meridian's agent service is not available.")));
    s.on("close", () => fail(new Error("Meridian's agent service closed the connection.")));
  });
}

/** Agents started by another agent belong to its task: same room, same permissions, same record. */
const parents = new Map();
const owner = (key) => { let k = key || ""; for (let i = 0; i < 8 && parents.has(k); i++) k = parents.get(k); return k; };

export default {
  id: "meridian",
  name: "Meridian",
  description: "Meridian's tools, rooms and permissions for OpenClaw agents.",
  register(api) {
    for (const t of TOOLS) {
      api.registerTool((ctx) => ({
        name: t.name, label: t.label || t.name, description: t.description, parameters: t.input_schema, executionMode: "sequential",
        async execute(id, params, signal) {
          const a = await ask({ op: "call", id, session: owner(ctx.sessionKey), name: t.name, input: params ?? {} }, signal);
          const content = (Array.isArray(a.content) ? a.content : [{ type: "text", text: a.content }]).map((c) => c.type === "image" ? { type: "image", data: c.source.data, mimeType: c.source.media_type } : { type: "text", text: c.text || "(nothing)" });
          return { content, details: { ok: !a.failed } };
        },
      }), { name: t.name, workspaceAccess: false });
    }
    // OpenClaw's own tools that act beyond the conversation need the user's word as well. No answer means no.
    api.on("before_tool_call", async (e, ctx) => {
      if (TOOLS.some((t) => t.name === e.toolName)) return;
      const a = await ask({ op: "allow", id: e.toolCallId || "", session: owner(ctx?.sessionKey), name: e.toolName, input: e.params ?? {} }).catch((x) => ({ allowed: false, reason: String(x.message || x) }));
      if (!a.allowed) return { block: true, blockReason: a.reason || "The user did not allow this." };
    });
    api.on("subagent_spawned", (e, ctx) => { const p = ctx?.requesterSessionKey; if (e.childSessionKey && p) parents.set(e.childSessionKey, p); });
    api.on("subagent_ended", (e) => { if (e.targetSessionKey) setTimeout(() => parents.delete(e.targetSessionKey), 60_000).unref(); });
    // Where the agent is and how it should work, which depends on the task
    api.on("before_prompt_build", async (e, ctx) => { const a = await ask({ op: "about", session: owner(ctx?.sessionKey) }).catch(() => null); return a?.text ? { appendSystemContext: a.text } : undefined; });
  },
};
