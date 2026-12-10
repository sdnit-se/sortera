import { Context, Effect, Schema } from "effect";
import { ask } from "./clef.ts";
import { type Config, Decision, type Facts, decide } from "./domain.ts";
import { Gmail } from "./gmail.ts";

export class Crm extends Context.Service<
  Crm,
  { readonly facts: (address: string) => Effect.Effect<Facts> }
>()("sortera/Crm") {}

export const Previewed = Schema.Struct({
  from: Schema.String,
  subject: Schema.String,
  decision: Decision,
  tokens: Schema.Number,
});

export const preview = (config: Config, limit: number) =>
  Effect.gen(function* () {
    const gmail = yield* Gmail;
    const crm = yield* Crm;
    const me = yield* gmail.me;
    const ids = yield* gmail.recent(limit);
    return yield* Effect.forEach(
      ids,
      (id) =>
        Effect.gen(function* () {
          const mail = yield* gmail.mail(id, me);
          const facts = yield* crm.facts(mail.from.address);
          const { answers, tokens } = yield* ask(config, mail, facts);
          return {
            from: mail.from.address,
            subject: mail.subject,
            decision: decide(config, mail, facts, answers),
            tokens,
          };
        }),
      { concurrency: 5 },
    );
  });
