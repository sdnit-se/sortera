import assert from "node:assert/strict";
import { test } from "node:test";
import { Effect, Layer } from "effect";
import { DEFAULTS } from "../src/domain.ts";
import { preview } from "../src/work.ts";
import { FIXTURES, asExpected, fakeClef, fakeCrm, fakeGmail } from "./fakes.ts";

const run = (gmail = fakeGmail(), clef = fakeClef()) =>
  Effect.runPromise(
    preview(DEFAULTS, FIXTURES.length).pipe(
      Effect.provide(Layer.mergeAll(gmail.layer, clef.layer, fakeCrm())),
    ),
  );

const only = (id: string) => fakeGmail(FIXTURES.filter((fixture) => fixture.id === id));
const subject = (state: Record<string, unknown>) => String(state["subject"]);

test("a preview decides every mail and changes nothing in Gmail", async () => {
  const gmail = fakeGmail();
  const mails = await run(gmail);
  assert.equal(mails.length, FIXTURES.length);
  assert.deepEqual(
    mails.map((mail) => mail.decision.label),
    FIXTURES.map((fixture) => fixture.expect),
  );
  assert.deepEqual([...new Set(gmail.calls.map((call) => call.method))], ["GET"]);
  assert.deepEqual([...new Set(gmail.calls.map((call) => call.format))], [null, "metadata"]);
});

test("a newsletter leaves the inbox, but never one from a customer", async () => {
  const mails = await run();
  const action = (id: string) => mails.find((mail) => mail.decision.messageId === id)?.decision;
  assert.equal(action("n1")?.action, "skipInbox");
  assert.equal(action("n6")?.label, "nyhetsbrev");
  assert.equal(action("n6")?.action, "label");
  assert.equal(action("n6")?.held, "known");
  assert.equal(action("a8")?.held, "known");
});

test("an unsure mail gets no label and stays where it is", async () => {
  const unsure = fakeClef((state) => ({ ...asExpected(state), p: 0.5 }));
  const [mail] = await run(only("n1"), unsure);
  assert.equal(mail?.decision.label, null);
  assert.equal(mail?.decision.action, null);
});

test("the model sees headers and Gmail's snippet, and nothing else", async () => {
  const clef = fakeClef();
  await run(fakeGmail(), clef);
  const keys = "from to_me recipients subject date is_reply bulk gmail_category crm text";
  for (const state of clef.states) {
    assert.deepEqual(Object.keys(state), keys.split(" "));
    assert.ok(String(state["text"]).length <= 200);
  }
  const k4 = clef.states.find((state) => subject(state).startsWith("Fråga om tidrapporten"));
  assert.equal(k4?.["recipients"], 2);
  assert.deepEqual(k4?.["crm"], { sender: "customer", company: "Nordkraft AB" });
  const n1 = clef.states.find((state) => subject(state).startsWith("Decembernytt"));
  assert.deepEqual(n1?.["bulk"], { list_id: true, unsubscribe: true, auto_submitted: false });
  assert.equal(n1?.["gmail_category"], "promotions");
  const u1 = clef.states.find((state) => subject(state).startsWith("Nytt uppdrag"));
  assert.equal(u1?.["to_me"], "list");
});

test("a decision holds no mail content", async () => {
  const stored = JSON.stringify((await run()).map((mail) => mail.decision));
  for (const fixture of FIXTURES) {
    for (const content of [fixture.subject, fixture.from, fixture.text.slice(0, 40)]) {
      assert.ok(!stored.includes(content), `${fixture.id} leaks ${content}`);
    }
  }
});

test("a Gmail answer that cannot be read fails without quoting the mail", async () => {
  const marker = "HEMLIGT-INNEHALL";
  const broken = fakeGmail(FIXTURES.slice(0, 1), { id: 7, snippet: marker, subject: marker });
  const failure = await run(broken).then(
    () => "no failure",
    (error: unknown) => `${String(error)} ${JSON.stringify(error)}`,
  );
  assert.match(failure, /GmailError/);
  assert.ok(!failure.includes(marker));
});
