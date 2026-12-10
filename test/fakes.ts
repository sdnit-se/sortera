import { Effect, Layer, Schema } from "effect";
import { DecisionModel } from "effect/ai";
import { HttpClient, type HttpClientRequest, HttpClientResponse } from "effect/http";
import { Facts, NONE } from "../src/domain.ts";
import { Gmail } from "../src/gmail.ts";
import { Crm } from "../src/work.ts";
import fresh from "./fresh.json" with { type: "json" };
import heldOut from "./heldout.json" with { type: "json" };
import mails from "./mails.json" with { type: "json" };

export const ME = "erik.lund@shebang.se";

const Fixture = Schema.Struct({
  id: Schema.String,
  expect: Schema.NullOr(Schema.String),
  from: Schema.String,
  subject: Schema.String,
  text: Schema.String,
  to: Schema.optionalKey(Schema.String),
  cc: Schema.optionalKey(Schema.String),
  headers: Schema.optionalKey(Schema.Record(Schema.String, Schema.String)),
  labels: Schema.optionalKey(Schema.Array(Schema.String)),
  crm: Schema.optionalKey(Facts),
});
export type Fixture = typeof Fixture.Type;
const decode = Schema.decodeUnknownSync(Schema.Array(Fixture));
export const FIXTURES = decode(mails);
export const HELD_OUT = decode(heldOut);
export const FRESH = decode(fresh);

const wire = (fixture: Fixture, url: URL) => {
  const wanted = url.searchParams.getAll("metadataHeaders");
  const headers = {
    From: fixture.from,
    To: fixture.to ?? ME,
    Cc: fixture.cc ?? "",
    Subject: fixture.subject,
    Date: "Wed, 9 Dec 2026 14:02:00 +0100",
    ...fixture.headers,
  };
  return {
    id: fixture.id,
    threadId: `t-${fixture.id}`,
    labelIds: fixture.labels ?? ["INBOX"],
    snippet: fixture.text.slice(0, 200),
    payload: {
      headers: Object.entries(headers)
        .filter(([name, value]) => wanted.includes(name) && value !== "")
        .map(([name, value]) => ({ name, value })),
    },
  };
};

const answer = (request: HttpClientRequest.HttpClientRequest, body: unknown, status = 200) =>
  HttpClientResponse.fromWeb(request, Response.json(body, { status }));

export const fakeGmail = (fixtures: ReadonlyArray<Fixture> = FIXTURES, broken?: unknown) => {
  const calls: Array<{ method: string; path: string; format: string | null }> = [];
  const http = HttpClient.make((request, url) =>
    Effect.sync(() => {
      calls.push({
        method: request.method,
        path: url.pathname,
        format: url.searchParams.get("format"),
      });
      if (url.pathname.endsWith("/profile")) return answer(request, { emailAddress: ME });
      if (url.pathname.endsWith("/messages")) {
        const limit = Number(url.searchParams.get("maxResults"));
        return answer(request, { messages: fixtures.slice(0, limit).map(({ id }) => ({ id })) });
      }
      const fixture = fixtures.find(({ id }) => url.pathname.endsWith(`/messages/${id}`));
      if (fixture === undefined) return answer(request, { error: "not found" }, 404);
      return answer(request, broken ?? wire(fixture, url));
    }),
  );
  return {
    calls,
    layer: Gmail.layer(Effect.succeed("fake-token")).pipe(
      Layer.provide(Layer.succeed(HttpClient.HttpClient, http)),
    ),
  };
};

export const fakeCrm = (fixtures: ReadonlyArray<Fixture> = FIXTURES) =>
  Layer.succeed(Crm, {
    facts: (address) =>
      Effect.succeed(
        fixtures.find(({ from }) => from.toLowerCase().includes(`<${address}>`))?.crm ?? {
          sender: "unknown",
        },
      ),
  });

type Script = (state: Record<string, unknown>) => { label: string; p: number; personal: number };

export const asExpected: Script = (state) => ({
  label: FIXTURES.find(({ subject }) => subject === state["subject"])?.expect ?? NONE,
  p: 0.93,
  personal: 0.05,
});

export const fakeClef = (script: Script = asExpected) => {
  const states: Array<Record<string, unknown>> = [];
  const model = DecisionModel.make({
    decide: ({ state, decisions }) =>
      Effect.sync(() => {
        const seen = state as Record<string, unknown>;
        states.push(seen);
        const { label: scripted, p, personal } = script(seen);
        const keys = decisions["label"]?._tag === "Classify" ? Object.keys(decisions["label"].criteria) : [];
        const label = keys.includes(scripted) ? scripted : NONE;
        return {
          answers: {
            label: {
              _tag: "Classify" as const,
              label,
              probabilities: Object.fromEntries(
                keys.map((key) => [key, key === label ? p : (1 - p) / (keys.length - 1)]),
              ),
            },
            personal: { _tag: "Probability" as const, probability: personal },
          },
          usage: { inputTokens: 500, outputTokens: 0 },
        };
      }),
  });
  return { states, layer: Layer.effect(DecisionModel.DecisionModel, model) };
};
