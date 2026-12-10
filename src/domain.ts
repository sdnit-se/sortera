import { Schema } from "effect";

export const Action = Schema.Literals(["label", "skipInbox", "skipInboxRead", "star"]);

export const Label = Schema.Struct({
  key: Schema.String,
  name: Schema.String,
  description: Schema.String,
  action: Action,
  on: Schema.Boolean,
});

export const Config = Schema.Struct({ labels: Schema.Array(Label) });
export type Config = typeof Config.Type;

export const Facts = Schema.Struct({
  sender: Schema.Literals(["customer", "prospect", "candidate", "partner", "colleague", "unknown"]),
  company: Schema.optionalKey(Schema.String),
});
export type Facts = typeof Facts.Type;

export const Mail = Schema.Struct({
  id: Schema.String,
  threadId: Schema.String,
  from: Schema.Struct({ name: Schema.String, address: Schema.String }),
  toMe: Schema.Literals(["direct", "cc", "list"]),
  recipients: Schema.Number,
  subject: Schema.String,
  date: Schema.String,
  isReply: Schema.Boolean,
  bulk: Schema.Struct({
    listId: Schema.Boolean,
    unsubscribe: Schema.Boolean,
    autoSubmitted: Schema.Boolean,
  }),
  category: Schema.NullOr(Schema.String),
  snippet: Schema.String,
});
export type Mail = typeof Mail.Type;

export const Answers = Schema.Struct({
  label: Schema.Record(Schema.String, Schema.Number),
  personal: Schema.Number,
});
export type Answers = typeof Answers.Type;

export const Decision = Schema.Struct({
  messageId: Schema.String,
  threadId: Schema.String,
  choice: Schema.String,
  label: Schema.NullOr(Schema.String),
  p: Schema.Number,
  personal: Schema.Number,
  action: Schema.NullOr(Action),
  held: Schema.NullOr(Schema.Literals(["known", "reply", "unsure", "personal"])),
});
export type Decision = typeof Decision.Type;

export const NONE = "inget";
export const LIMITS = { label: 0.6, move: 0.8, personal: 0.2 };

export const moves = (action: Decision["action"]) =>
  action === "skipInbox" || action === "skipInboxRead";

export const decide = (config: Config, mail: Mail, facts: Facts, answers: Answers): Decision => {
  const [key, p] = Object.entries(answers.label).reduce(
    (best, next) => (next[1] > best[1] ? next : best),
    [NONE, 0],
  );
  const label = config.labels.find((candidate) => candidate.on && candidate.key === key);
  const base = {
    messageId: mail.id,
    threadId: mail.threadId,
    choice: key,
    p,
    personal: answers.personal,
  };
  if (label === undefined || p < LIMITS.label) {
    return { ...base, label: null, action: null, held: null };
  }
  const held = !moves(label.action)
    ? null
    : facts.sender !== "unknown"
      ? "known"
      : mail.isReply
        ? "reply"
        : p < LIMITS.move
          ? "unsure"
          : answers.personal > LIMITS.personal
            ? "personal"
            : null;
  return { ...base, label: key, action: held === null ? label.action : "label", held };
};

const label = (
  key: string,
  name: string,
  action: typeof Action.Type,
  description: string,
): typeof Label.Type => ({ key, name, description, action, on: true });

export const DEFAULTS: Config = {
  labels: [
    label(
      "kunder",
      "Kunder",
      "label",
      "Mail som en människa hos en kund eller möjlig kund har skrivit till mig, oavsett vad det handlar om: frågor, svar, offerter, avtal, bokningar, intervjuer med våra konsulter och synpunkter på leveransen.",
    ),
    label(
      "uppdrag",
      "Uppdrag",
      "label",
      "Förfrågningar om konsultuppdrag från konsultmäklare, portaler och upphandlingar: uppdragsbeskrivningar, avrop, utskick om nya uppdrag och besked om tillsättning.",
    ),
    label(
      "kandidater",
      "Kandidater",
      "label",
      "Mail från eller om personer som söker jobb hos oss eller erbjuds som konsulter: ansökningar, cv, tillgänglighet, intervjuer och svar från kandidater vi har kontaktat.",
    ),
    label(
      "moten",
      "Möten",
      "label",
      "Automatiska utskick från en kalender: inbjudningar, svar på inbjudningar, ändrade, föreslagna och inställda kalenderhändelser.",
    ),
    label(
      "ekonomi",
      "Ekonomi",
      "label",
      "Fakturor, kvitton, betalningspåminnelser, utlägg, moms och skatt, och besked från bank eller ekonomisystem.",
    ),
    label(
      "aviseringar",
      "Aviseringar",
      "skipInbox",
      "Automatiska meddelanden från tjänster och verktyg: LinkedIn, Slack, Google, Teams, inloggningskoder, kommentarer och påminnelser som ingen människa har skrivit.",
    ),
    label(
      "nyhetsbrev",
      "Nyhetsbrev",
      "skipInbox",
      "Nyhetsbrev, reklam, erbjudanden och inbjudningar till event som skickas till många mottagare.",
    ),
    label(
      "saljmail",
      "Säljmail",
      "label",
      "Någon jag inte känner vill sälja något till mig eller boka ett möte: kalla utskick och uppföljningar på dem.",
    ),
  ],
};
