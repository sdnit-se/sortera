import assert from "node:assert/strict";
import { test } from "node:test";
import { type Answers, DEFAULTS, type Facts, type Mail, NONE, decide } from "../src/domain.ts";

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
  snippet: "",
};
const stranger: Facts = { sender: "unknown" };
const says = (label: string, p: number, personal = 0.05): Answers => ({
  label: { [label]: p, annat: 1 - p },
  personal,
});
const outcome = (answers: Answers, facts = stranger, changes: Partial<Mail> = {}) => {
  const { label, action, held } = decide(DEFAULTS, { ...mail, ...changes }, facts, answers);
  return [label, action, held];
};

test("a label needs 0.60, and moving a mail needs 0.80", () => {
  assert.deepEqual(outcome(says("kunder", 0.59)), [null, null, null]);
  assert.deepEqual(outcome(says("kunder", 0.6)), ["kunder", "label", null]);
  assert.deepEqual(outcome(says("nyhetsbrev", 0.79)), ["nyhetsbrev", "label", "unsure"]);
  assert.deepEqual(outcome(says("nyhetsbrev", 0.8)), ["nyhetsbrev", "skipInbox", null]);
});

test("no label when the model picks none, an unknown label or one switched off", () => {
  assert.deepEqual(outcome(says(NONE, 0.99)), [null, null, null]);
  assert.deepEqual(outcome(says("okand", 0.99)), [null, null, null]);
  const off = { labels: DEFAULTS.labels.map((label) => ({ ...label, on: label.key !== "kunder" })) };
  assert.equal(decide(off, mail, stranger, says("kunder", 0.99)).label, null);
});

test("mail from anyone the CRM knows is never moved", () => {
  for (const sender of ["customer", "prospect", "candidate", "partner", "colleague"] as const) {
    assert.deepEqual(outcome(says("aviseringar", 0.99), { sender }), ["aviseringar", "label", "known"]);
  }
});

test("a reply and a personal mail are never moved", () => {
  assert.deepEqual(outcome(says("nyhetsbrev", 0.99), stranger, { isReply: true }), [
    "nyhetsbrev",
    "label",
    "reply",
  ]);
  assert.deepEqual(outcome(says("nyhetsbrev", 0.99, 0.21)), ["nyhetsbrev", "label", "personal"]);
  assert.deepEqual(outcome(says("nyhetsbrev", 0.99, 0.2)), ["nyhetsbrev", "skipInbox", null]);
});
