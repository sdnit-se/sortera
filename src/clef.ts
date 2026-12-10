import { Data, Effect, Schedule, Schema } from "effect";
import { Decision, DecisionModel } from "effect/ai";
import { HttpClient } from "effect/http";
import { type Answers, type Config, type Facts, type Mail, NONE } from "./domain.ts";

export class AllowanceUsedUp extends Data.TaggedError("AllowanceUsedUp") {}

export const paced = (client: HttpClient.HttpClient): HttpClient.HttpClient =>
  HttpClient.retryTransient(
    HttpClient.transform(client, (effect) =>
      Effect.tapError(effect, (error) =>
        error.response?.status !== 429
          ? Effect.void
          : error.response.text.pipe(
              Effect.orElseSucceed(() => ""),
              Effect.flatMap((body) =>
                body.includes('"code":4006') ? Effect.die(new AllowanceUsedUp()) : Effect.void,
              ),
            ),
      ),
    ),
    { times: 8, schedule: Schedule.exponential("1 second") },
  );

export const State = Schema.Struct({
  from: Schema.Struct({ name: Schema.String, address: Schema.String }),
  to_me: Schema.String,
  recipients: Schema.Number,
  subject: Schema.String,
  date: Schema.String,
  is_reply: Schema.Boolean,
  bulk: Schema.Struct({
    list_id: Schema.Boolean,
    unsubscribe: Schema.Boolean,
    auto_submitted: Schema.Boolean,
  }),
  gmail_category: Schema.NullOr(Schema.String),
  crm: Schema.Struct({ sender: Schema.String, company: Schema.NullOr(Schema.String) }),
  text: Schema.String,
});

const questions = (config: Config) =>
  Decision.make({
    input: State,
    decisions: {
      label: Decision.classify({
        instructions: "Vilken etikett passar mailet bäst?",
        criteria: {
          ...Object.fromEntries(
            config.labels.filter((label) => label.on).map((label) => [label.key, label.description]),
          ),
          [NONE]:
            "Privata mail, internt småprat mellan kollegor och annat som inte hör till någon av de andra etiketterna.",
        },
      }),
      personal: Decision.probability({
        instructions: "Har en människa skrivit det här mailet personligen till mottagaren?",
      }),
    },
  });

export const ask = (config: Config, mail: Mail, facts: Facts) =>
  DecisionModel.decide(questions(config), {
    input: {
      from: mail.from,
      to_me: mail.toMe,
      recipients: mail.recipients,
      subject: mail.subject,
      date: mail.date,
      is_reply: mail.isReply,
      bulk: {
        list_id: mail.bulk.listId,
        unsubscribe: mail.bulk.unsubscribe,
        auto_submitted: mail.bulk.autoSubmitted,
      },
      gmail_category: mail.category,
      crm: { sender: facts.sender, company: facts.company ?? null },
      text: mail.snippet,
    },
  }).pipe(
    Effect.map(({ answers, usage }) => ({
      answers: {
        label: answers.label.probabilities,
        personal: answers.personal.probability,
      } satisfies Answers,
      tokens: usage.inputTokens ?? 0,
    })),
  );
