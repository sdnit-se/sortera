import { CloudflareClient, CloudflareDecisionModel } from "@effect/ai-cloudflare";
import { Duration, Effect, Layer, Schedule } from "effect";
import { FetchHttpClient, HttpClient } from "effect/http";
import { ask } from "../src/clef.ts";
import { DEFAULTS, NONE, moves } from "../src/domain.ts";
import { Gmail } from "../src/gmail.ts";
import { preview } from "../src/work.ts";
import { FIXTURES, FRESH, type Fixture, HELD_OUT, ME, fakeCrm, fakeGmail } from "../test/fakes.ts";

type Model = "clef" | "clef-flash";
const DOLLARS_PER_MILLION_TOKENS: Record<Model, number> = { clef: 0.24, "clef-flash": 0.038 };
const MOVING = DEFAULTS.labels.filter((label) => moves(label.action)).map((label) => label.key);

const retried = (client: HttpClient.HttpClient) =>
  HttpClient.retryTransient(client, { times: 8, schedule: Schedule.exponential("1 second") });

const clef = (model: Model, retry: boolean) => {
  const calls: Array<{ ms: number; status: number }> = [];
  const timed = (client: HttpClient.HttpClient) =>
    HttpClient.transform(client, (effect) =>
      Effect.timed(effect).pipe(
        Effect.map(([took, response]) => {
          calls.push({ ms: Duration.toMillis(took), status: response.status });
          return response;
        }),
        Effect.tapError((error) =>
          Effect.sync(() => calls.push({ ms: 0, status: error.response?.status ?? 0 })),
        ),
      ),
    );
  const layer = CloudflareDecisionModel.layer({ model }).pipe(
    Layer.provide(
      CloudflareClient.layerConfig({
        transformClient: (client) => (retry ? retried(timed(client)) : timed(client)),
      }),
    ),
    Layer.provide(FetchHttpClient.layer),
  );
  return { calls, layer };
};

const percentile = (values: ReadonlyArray<number>, share: number) =>
  Math.round(values.toSorted((a, b) => a - b)[Math.floor(values.length * share)] ?? 0);

const accuracy = async (set: string, fixtures: ReadonlyArray<Fixture>, model: Model) => {
  const { calls, layer } = clef(model, true);
  const started = Date.now();
  const mails = await Effect.runPromise(
    preview(DEFAULTS, fixtures.length).pipe(
      Effect.provide(Layer.mergeAll(fakeGmail(fixtures).layer, fakeCrm(fixtures), layer)),
    ),
  );
  const minutes = (Date.now() - started) / 60_000;
  const rows = mails.map(({ decision, tokens }, index) => {
    const fixture = fixtures[index];
    return {
      id: decision.messageId,
      expect: fixture?.expect ?? null,
      mayMove: MOVING.includes(fixture?.expect ?? "") && fixture?.crm === undefined,
      decision,
      tokens,
    };
  });
  const count = (keep: (row: (typeof rows)[number]) => boolean, among = rows) =>
    among.filter(keep).length;
  const tokens = rows.reduce((total, row) => total + row.tokens, 0) / rows.length;
  const ok = calls.filter((call) => call.status === 200).map((call) => call.ms);
  const perLabel = [...DEFAULTS.labels.map((label) => label.key), null].map((key) => {
    const mine = rows.filter((row) => row.expect === key);
    return `${key ?? NONE} ${count((row) => row.decision.label === key, mine)}/${mine.length}`;
  });
  return {
    summary: [
      set,
      model,
      `${rows.length}`,
      `${count((row) => row.decision.choice === (row.expect ?? NONE))}`,
      `${count((row) => row.decision.label === row.expect)}`,
      `${count((row) => row.expect !== null && row.decision.label === null)}`,
      `${count((row) => row.decision.label !== null && row.decision.label !== row.expect)}`,
      `${count((row) => moves(row.decision.action) && row.mayMove)} of ${count((row) => row.mayMove)}`,
      `${count((row) => moves(row.decision.action) && !row.mayMove)}`,
      `${percentile(ok, 0.5)} / ${percentile(ok, 0.95)} ms`,
      `${Math.round(tokens)}`,
      `$${((tokens * 1000 * DOLLARS_PER_MILLION_TOKENS[model]) / 1e6).toFixed(3)}`,
      `${calls.filter((call) => call.status === 429).length} of ${calls.length} at ${Math.round(calls.length / minutes)}/min`,
    ],
    detail: [
      `${set}, ${model}: ${perLabel.join(", ")}`,
      ...rows
        .filter((row) => row.decision.label !== row.expect)
        .map(
          ({ id, expect, decision }) =>
            `  ${id}: ${expect ?? NONE} → ${decision.label ?? "unsure"} (${decision.choice} ${decision.p.toFixed(2)})`,
        ),
    ],
  };
};

const burst = async (model: Model, requests: number) => {
  const { calls, layer } = clef(model, false);
  const started = Date.now();
  await Effect.runPromise(
    Effect.gen(function* () {
      const gmail = yield* Gmail;
      const mail = yield* gmail.mail(FIXTURES[0]?.id ?? "", ME);
      yield* Effect.forEach(
        Array.from({ length: requests }),
        () => Effect.ignore(ask(DEFAULTS, mail, { sender: "unknown" })),
        { concurrency: "unbounded" },
      );
    }).pipe(Effect.provide(Layer.mergeAll(fakeGmail().layer, layer))),
  );
  const statuses = Object.entries(Object.groupBy(calls, (call) => String(call.status)))
    .map(([status, group]) => `${group?.length} × ${status}`)
    .join(", ");
  const seconds = ((Date.now() - started) / 1000).toFixed(1);
  console.log(`burst ${model}: ${requests} requests in ${seconds} s: ${statuses}`);
};

const size = Number(process.argv[2] ?? 0);
if (size > 0) {
  await burst("clef", size);
  await burst("clef-flash", size);
} else {
  const head =
    "| Mails | Model | Count | Top choice right | Outcome right | Left unsure | Wrong label | Moved | Wrongly moved | Latency p50 / p95 | Tokens per mail | Cost per 1,000 | 429s |";
  console.log(`${head}\n${head.replace(/[^|]+/g, "---")}`);
  const details: Array<string> = [];
  for (const [set, fixtures] of [
    ["tuning", FIXTURES],
    ["second", HELD_OUT],
    ["fresh", FRESH],
  ] as const) {
    for (const model of ["clef", "clef-flash"] as const) {
      const { summary, detail } = await accuracy(set, fixtures, model);
      console.log(`| ${summary.join(" | ")} |`);
      details.push(...detail);
    }
  }
  console.log(`\n${details.join("\n")}`);
}
