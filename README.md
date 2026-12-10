# Sortera

Sortera labels and tidies a person's Gmail with Cloudflare's decision model Clef. This first slice previews a mailbox: it reads the latest mails' headers and Gmail's snippet, asks Clef which label fits, and says what it would do. It cannot change Gmail. The source holds no call that writes, and a test fails if one appears.

The design is in `mail-organizer-design.md`, kept outside this repository for now.

## Run it

```sh
mise install && bun install
mise run check   # size budget, types, lint, tests; needs no network and no account
mise run eval    # the fixture mails through the real Clef; prints the table below
```

`mise run eval` reads `CLOUDFLARE_ACCOUNT_ID` and `CLOUDFLARE_API_TOKEN` from the file `SORTERA_ENV` names, by default `~/private/sortera/cloudflare.env`. `node tools/eval.ts 300` sends 300 requests at once to find the rate limit.

## What is here

| File | What it holds |
|---|---|
| `src/domain.ts` | The labels, the default set in Swedish, the thresholds, and `decide()`, the one pure function that turns Clef's answer into a decision |
| `src/clef.ts` | The state sent to the model and the two questions asked |
| `src/gmail.ts` | A read-only Gmail client: profile, list, and one mail's headers and snippet |
| `src/work.ts` | `preview()` |
| `src/api.ts` | The tools `config.get` and `preview`, served as MCP 2026-07-28 |
| `test/` | A fake Gmail that speaks Gmail's wire format, a fake Clef, and 107 synthetic mails in three sets |
| `tools/` | `budget.ts` holds the size ceilings in `budget.json`. `eval.ts` measures Clef |

Clef is reached through Effect's `DecisionModel` and `@effect/ai-cloudflare`, so this repository holds no HTTP code for it.

## Results on synthetic mail, 10 December 2026

No real mailbox was read. Every mail is made up, in Swedish and English, with the label a seller would expect. The first set of 65 was used to set the wording and the thresholds. The second set of 24 was written afterwards and run once with those settings.

Full preview path, thresholds 0.60 to label and 0.80 to move, first label descriptions:

| Mails | Model | Count | Top choice right | Outcome right | Left unsure | Wrong label | Moved | Wrongly moved | Latency p50 / p95 | Tokens per mail | Cost per 1,000 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| first | clef | 65 | 59 | 58 | 7 | 0 | 10 of 13 | 0 | 201 / 424 ms | 793 | $0.190 |
| first | clef-flash | 65 | 58 | 59 | 4 | 2 | 7 of 13 | 0 | 248 / 467 ms | 793 | $0.030 |
| second | clef | 24 | 20 | 18 | 3 | 3 | 4 of 6 | 0 | 208 / 537 ms | 791 | $0.190 |
| second | clef-flash | 24 | 21 | 18 | 4 | 2 | 0 of 6 | 0 | 223 / 414 ms | 791 | $0.030 |

Right per label, both sets together (89 mails):

| Model | Kunder | Uppdrag | Kandidater | Möten | Ekonomi | Aviseringar | Nyhetsbrev | Säljmail | No label |
|---|---|---|---|---|---|---|---|---|---|
| clef | 7/12 | 8/10 | 8/9 | 7/8 | 7/10 | 11/11 | 10/10 | 8/8 | 10/11 |
| clef-flash | 7/12 | 9/10 | 9/9 | 8/8 | 10/10 | 10/11 | 7/10 | 7/8 | 10/11 |

- **Outcome right** counts a mail that got its expected label, or correctly got none. **Moved** is out of the mails that may leave the inbox: notifications and newsletters from senders the CRM does not know.
- **Cost** is tokens per mail times the listed price, $0.24 and $0.038 per million input tokens.
- **Latency** is the whole HTTPS round trip from a machine in Sweden.

### What the runs showed

1. **Swedish works.** English instructions gave the same result as Swedish ones: 61 against 59 to 61 top choices right of 65.
2. **Clef's probabilities stop near 0.93.** The design's thresholds, 0.75 and 0.90, left a third of the mails unsure and moved 2 of 13. They are now 0.60 and 0.80. They were set on the first set, and the second set shows the cost: 3 wrong labels in 24.
3. **No mail was wrongly moved** in any run. Bulk mail scored at most 0.07 on "a person wrote this to me", so that question is a strong second check.
4. **All three wrong labels are overlaps between who and what:** a customer writing about an interview, a candidate answering about an opportunity, a school moving a parents' meeting. Clearer label descriptions fixed them. With the descriptions now in `domain.ts`, the label question alone gave clef 60 right and 0 wrong on the first set, and 22 right and 0 wrong on the second. Those descriptions were written after reading the second set's misses, so that number is not a clean one.
5. **Reading more of the mail did not pay.** Asking again with the mail text labelled 52 of 57 against 50 with the snippet, for half as many tokens again. It was removed. Sortera reads no mail body. These mails are short, so this needs a second look on real mail.
6. **clef-flash labels about as well but moves less and mixes newsletters with sales mail.** clef stays the choice.
7. **Rate limit:** none at 1,100 requests a minute with five at a time. Sent all at once, clef answered 894 of 1,000 and clef-flash 298 of 1,000; the rest got 429.
8. **The account is on the free plan.** Its 10,000 neurons a day ran out during these runs, mostly from the burst tests. Cloudflare answers that with a 429 and code 4006, which a client must not treat as a rate limit to retry. Sortera needs Workers Paid.

### Not measured yet

The third set, `test/fresh.json`, holds 18 mails written after the descriptions changed. It has not been run, because the day's free allowance ran out. `mise run eval` runs all three sets and gives the clean number for the settings in this commit.

## Keeping processing in the EU

Workers AI cannot be pinned to the EU. The cheapest EU path known is the open clef-flash weights on one rented 24 GB GPU: roughly €200 a month on a dedicated GPU server in Germany or Finland, or $650 to $850 a month for an AWS GPU instance kept on in eu-north-1. Those prices are from memory, not checked. The larger clef needs a far bigger GPU, at several thousand a month. On Workers AI the same work costs under a dollar a month.
