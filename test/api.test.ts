import assert from "node:assert/strict";
import { test } from "node:test";
import { Effect, Layer } from "effect";
import { mcp } from "../src/api.ts";
import { DEFAULTS } from "../src/domain.ts";
import { fakeClef, fakeCrm, fakeGmail } from "./fakes.ts";

const gmail = fakeGmail();
const handle = mcp();
const member = await Effect.runPromise(
  Effect.scoped(Layer.build(Layer.mergeAll(gmail.layer, fakeClef().layer, fakeCrm()))),
);

const post = async (method: string, params: Record<string, unknown> = {}) => {
  const response = await handle(
    new Request("http://localhost/mcp", {
      method: "POST",
      headers: {
        "content-type": "application/json",
        accept: "application/json, text/event-stream",
        "mcp-protocol-version": "2026-07-28",
        "mcp-method": method,
        ...(typeof params["name"] === "string" ? { "mcp-name": params["name"] } : {}),
      },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 1,
        method,
        params: {
          ...params,
          _meta: {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
          },
        },
      }),
    }),
    member,
  );
  return (await response.json()).result;
};

test("an agent finds two read-only tools, each with a typed result", async () => {
  const { tools } = await post("tools/list");
  assert.deepEqual(
    tools.map((tool: { name: string }) => tool.name),
    ["config.get", "preview"],
  );
  for (const tool of tools) {
    assert.equal(tool.annotations.readOnlyHint, true);
    assert.equal(tool.outputSchema.type, "object");
  }
});

test("an agent reads the labels and previews a change without touching Gmail", async () => {
  const config = (await post("tools/call", { name: "config.get", arguments: {} })).structuredContent;
  assert.deepEqual(config, DEFAULTS);

  const labels = DEFAULTS.labels.filter((label) => label.key !== "nyhetsbrev");
  const { structuredContent, isError } = await post("tools/call", {
    name: "preview",
    arguments: { limit: 65, config: { labels } },
  });
  assert.notEqual(isError, true);
  assert.equal(structuredContent.mails.length, 65);
  const newsletter = structuredContent.mails.find(
    (mail: { decision: { messageId: string } }) => mail.decision.messageId === "n1",
  );
  assert.equal(newsletter.decision.label, null);
  assert.deepEqual([...new Set(gmail.calls.map((call) => call.method))], ["GET"]);
});
