import { Effect, Layer, Schema } from "effect";
import { DecisionModel, McpProtocol, McpServer, Tool, Toolkit } from "effect/ai";
import { HttpRouter, HttpServer } from "effect/http";
import { Config, DEFAULTS } from "./domain.ts";
import { Gmail } from "./gmail.ts";
import { Crm, Previewed, preview } from "./work.ts";

const read = <Name extends string, Parameters extends Schema.Top, Success extends Schema.Top>(
  name: Name,
  description: string,
  parameters: Parameters,
  success: Success,
) =>
  Tool.make(name, {
    description,
    parameters,
    success,
    failure: Schema.String,
    failureMode: "return",
    dependencies: [Gmail, Crm, DecisionModel.DecisionModel],
  })
    .annotate(Tool.Readonly, true)
    .annotate(Tool.Destructive, false)
    .annotate(Tool.Idempotent, true)
    .annotate(Tool.OpenWorld, false);

const Tools = Toolkit.make(
  read(
    "config.get",
    "The labels mail is sorted into. Each description is the text the model judges a mail against.",
    Tool.EmptyParams,
    Config,
  ),
  read(
    "preview",
    "Decide the latest received mails with the saved labels, or with `config` to try a change. Nothing in Gmail changes. `label` null means the model was not sure, and `held` says why a mail would stay in the inbox.",
    Schema.Struct({
      limit: Schema.optionalKey(Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 200 }))),
      config: Schema.optionalKey(Config),
    }),
    Schema.Struct({ mails: Schema.Array(Previewed) }),
  ),
);

const handlers = Tools.toLayer({
  "config.get": () => Effect.succeed(DEFAULTS),
  preview: ({ limit = 50, config = DEFAULTS }) =>
    preview(config, limit).pipe(
      Effect.map((mails) => ({ mails })),
      Effect.mapError((error) =>
        error._tag === "GmailError"
          ? `gmail ${error.op} ${error.status ?? "unreadable"}`
          : `model ${error.reason._tag}`,
      ),
    ),
});

export const mcp = () =>
  HttpRouter.toWebHandler(
    McpServer.layerHttp({
      name: "sortera",
      version: "0.1.0",
      instructions:
        "Sortera labels a person's Gmail. Read the labels with config.get, then run preview to see where the latest mails would go.",
      path: "/mcp",
      protocols: [McpProtocol.v2026_07_28],
      allowSubscriptions: false,
      registrations: McpServer.toolkit(Tools).pipe(Layer.provide(handlers)),
    }).pipe(Layer.provide(HttpServer.layerServices)),
    { disableLogger: true },
  ).handler;
