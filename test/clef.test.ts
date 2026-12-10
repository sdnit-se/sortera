import assert from "node:assert/strict";
import { test } from "node:test";
import { CloudflareClient, CloudflareDecisionModel } from "@effect/ai-cloudflare";
import { Cause, Effect, Exit, Layer, Redacted } from "effect";
import { HttpClient, HttpClientResponse } from "effect/http";
import { ask, paced } from "../src/clef.ts";
import { DEFAULTS, type Mail, NONE } from "../src/domain.ts";

const mail: Mail = {
  id: "m",
  threadId: "t",
  from: { name: "Avsändare", address: "avsandare@example.se" },
  toMe: "direct",
  recipients: 1,
  subject: "Ämne",
  date: "Wed, 9 Dec 2026 14:02:00 +0100",
  isReply: false,
  bulk: { listId: false, unsubscribe: false, autoSubmitted: false },
  category: null,
  snippet: "Hej",
};
const keys = [...DEFAULTS.labels.map((label) => label.key), NONE];
const answered = {
  success: true,
  result: {
    model: "clef",
    answers: {
      label: {
        type: "choice",
        choice: "kunder",
        confidence: 0.9,
        probabilities: Object.fromEntries(keys.map((key) => [key, key === "kunder" ? 0.92 : 0.01])),
      },
      personal: { type: "noul", noul: 0.9 },
    },
    usage: { input_tokens: 10, output_tokens: 0 },
  },
};
const refused = (code: number) => ({ success: false, result: {}, errors: [{ code, message: "no" }] });

const asking = (answers: ReadonlyArray<[status: number, body: unknown]>) => {
  let calls = 0;
  const http = HttpClient.make((request) =>
    Effect.sync(() => {
      const [status, body] = answers[Math.min(calls, answers.length - 1)] ?? [500, {}];
      calls += 1;
      return HttpClientResponse.fromWeb(request, Response.json(body, { status }));
    }),
  );
  const clef = CloudflareDecisionModel.layer({ model: "clef" }).pipe(
    Layer.provide(
      CloudflareClient.layer({
        accountId: "account",
        apiKey: Redacted.make("token"),
        transformClient: paced,
      }),
    ),
    Layer.provide(Layer.succeed(HttpClient.HttpClient, http)),
  );
  return Effect.runPromiseExit(ask(DEFAULTS, mail, { sender: "unknown" }).pipe(Effect.provide(clef))).then(
    (exit) => ({ exit, calls: () => calls }),
  );
};

test("a rate limit is waited out and the mail still gets its answer", async () => {
  const { exit, calls } = await asking([
    [429, refused(3040)],
    [200, answered],
  ]);
  assert.ok(Exit.isSuccess(exit));
  assert.equal(calls(), 2);
});

test("a used-up daily allowance stops at once and is not retried", async () => {
  const { exit, calls } = await asking([[429, refused(4006)]]);
  assert.ok(Exit.isFailure(exit));
  assert.match(String(Cause.squash(exit.cause)), /AllowanceUsedUp/);
  assert.equal(calls(), 1);
});
