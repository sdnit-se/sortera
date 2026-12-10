import { Context, Data, Effect, Layer, Schedule, Schema } from "effect";
import { HttpClient, HttpClientRequest, HttpClientResponse, type UrlParams } from "effect/http";
import type { Mail } from "./domain.ts";

export class GmailError extends Data.TaggedError("GmailError")<{
  readonly op: string;
  readonly status: number | undefined;
}> {}

const BASE = "https://gmail.googleapis.com/gmail/v1/users/me";
const HEADERS = [
  "From",
  "To",
  "Cc",
  "Subject",
  "Date",
  "List-Id",
  "List-Unsubscribe",
  "Auto-Submitted",
  "Precedence",
  "In-Reply-To",
];

const Profile = Schema.Struct({ emailAddress: Schema.String });
const List = Schema.Struct({
  messages: Schema.optionalKey(Schema.Array(Schema.Struct({ id: Schema.String }))),
});
const Message = Schema.Struct({
  id: Schema.String,
  threadId: Schema.String,
  labelIds: Schema.optionalKey(Schema.Array(Schema.String)),
  snippet: Schema.optionalKey(Schema.String),
  payload: Schema.optionalKey(
    Schema.Struct({
      headers: Schema.optionalKey(
        Schema.Array(Schema.Struct({ name: Schema.String, value: Schema.String })),
      ),
    }),
  ),
});

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'" };
const plain = (text: string) =>
  text
    .replace(/&(amp|lt|gt|quot|#39);/g, (_, name: string) => ENTITIES[name] ?? "")
    .replace(/\s+/g, " ")
    .trim();

const addresses = (value: string) =>
  (value.match(/[^\s<>,"]+@[^\s<>,"]+/g) ?? []).map((address) => address.toLowerCase());

const toMail = (message: typeof Message.Type, me: string): Mail => {
  const header = (name: string) =>
    message.payload?.headers?.find((entry) => entry.name.toLowerCase() === name)?.value ?? "";
  const from = header("from");
  const to = addresses(header("to"));
  const cc = addresses(header("cc"));
  return {
    id: message.id,
    threadId: message.threadId,
    from: {
      name: from.replace(/<.*>/, "").replaceAll('"', "").trim(),
      address: addresses(from)[0] ?? "",
    },
    toMe: to.includes(me) ? "direct" : cc.includes(me) ? "cc" : "list",
    recipients: to.length + cc.length,
    subject: header("subject"),
    date: header("date"),
    isReply: header("in-reply-to") !== "",
    bulk: {
      listId: header("list-id") !== "",
      unsubscribe: header("list-unsubscribe") !== "",
      autoSubmitted:
        !["", "no"].includes(header("auto-submitted").toLowerCase()) ||
        /bulk|list|junk/i.test(header("precedence")),
    },
    category:
      message.labelIds
        ?.find((label) => label.startsWith("CATEGORY_"))
        ?.slice(9)
        .toLowerCase() ?? null,
    snippet: plain(message.snippet ?? ""),
  };
};

export class Gmail extends Context.Service<
  Gmail,
  {
    readonly me: Effect.Effect<string, GmailError>;
    readonly recent: (limit: number) => Effect.Effect<ReadonlyArray<string>, GmailError>;
    readonly mail: (id: string, me: string) => Effect.Effect<Mail, GmailError>;
  }
>()("sortera/Gmail") {
  static readonly layer = (token: Effect.Effect<string>) =>
    Layer.effect(
      Gmail,
      Effect.gen(function* () {
        const client = (yield* HttpClient.HttpClient).pipe(
          HttpClient.filterStatusOk,
          HttpClient.retryTransient({ times: 4, schedule: Schedule.exponential("1 second") }),
        );
        const read = <A>(
          op: string,
          path: string,
          urlParams: UrlParams.Input,
          schema: Schema.Codec<A, unknown>,
        ) =>
          token.pipe(
            Effect.flatMap((bearer) =>
              client.execute(
                HttpClientRequest.get(BASE + path, { urlParams }).pipe(
                  HttpClientRequest.bearerToken(bearer),
                ),
              ),
            ),
            Effect.flatMap(HttpClientResponse.schemaBodyJson(schema)),
            Effect.mapError(
              (cause) =>
                new GmailError({
                  op,
                  status: cause._tag === "HttpClientError" ? cause.response?.status : undefined,
                }),
            ),
          );
        return {
          me: read("profile", "/profile", {}, Profile).pipe(
            Effect.map((profile) => profile.emailAddress.toLowerCase()),
          ),
          recent: (limit) =>
            read(
              "list",
              "/messages",
              { maxResults: limit, q: "-in:sent -in:draft -in:chats" },
              List,
            ).pipe(Effect.map((list) => (list.messages ?? []).map((message) => message.id))),
          mail: (id, me) =>
            read(
              "get",
              `/messages/${id}`,
              [["format", "metadata"], ...HEADERS.map((name) => ["metadataHeaders", name] as const)],
              Message,
            ).pipe(Effect.map((message) => toMail(message, me))),
        };
      }),
    );
}
