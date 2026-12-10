# Sortera

Sortera labels and tidies a person's Gmail with Cloudflare's decision model Clef. This first slice previews a mailbox: it reads the latest mails' headers and Gmail's snippet, asks Clef which label fits, and says what it would do. It cannot change Gmail. The source holds no call that writes, and a test fails if one appears.

The design is in `mail-organizer-design.md`, kept outside this repository for now.

## Run it

```sh
mise install && bun install
mise run check   # size budget, types, lint, tests; needs no network and no account
mise run eval    # the fixture mails through the real Clef; prints the table below
```

`mise run eval` reads `CLOUDFLARE_ACCOUNT_ID` and `CLOUDFLARE_API_TOKEN` from the file `SORTERA_ENV` names, by default `~/private/sortera/cloudflare.env`. It makes 214 calls. `node tools/eval.ts 300` sends 300 requests at once to find the rate limit.

## What is here

| File | What it holds |
|---|---|
| `src/domain.ts` | The labels, the default set in Swedish, the thresholds, and `decide()`, the one pure function that turns Clef's answer into a decision |
| `src/clef.ts` | The state sent to the model, the two questions asked, and the pacing: a rate limit is waited out, a used-up daily allowance stops at once |
| `src/gmail.ts` | A read-only Gmail client: profile, list, and one mail's headers and snippet |
| `src/work.ts` | `preview()` |
| `src/api.ts` | The tools `config.get` and `preview`, served as MCP 2026-07-28 |
| `test/` | A fake Gmail that speaks Gmail's wire format, a fake Clef, and 107 synthetic mails in three sets |
| `tools/` | `budget.ts` holds the size ceilings in `budget.json`. `eval.ts` measures Clef |

Clef is reached through Effect's `DecisionModel` and `@effect/ai-cloudflare`, so this repository holds no HTTP code for it.

## Results on synthetic mail, 10 December 2026

No real mailbox was read. Every mail is made up, in Swedish and English, with the label a seller would expect.

- **First set, 65 mails:** used to set the wording and the thresholds.
- **Second set, 24 mails:** written after that. Its misses led to clearer label descriptions.
- **Fresh set, 18 mails:** written after the descriptions changed, and run once. It is the clean number. It leans on the hard cases, where who wrote a mail and what it is about point to different labels.

Full preview path with the settings in this repository: 0.60 to label, 0.80 to move, 0.20 at most on "a person wrote this to me".

| Mails | Model | Count | Top choice right | Outcome right | Left unsure | Wrong label | Moved | Wrongly moved | Latency p50 / p95 | Tokens per mail | Cost per 1,000 | 429s |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| first | clef | 65 | 61 | 60 | 5 | 0 | 10 of 13 | 0 | 203 / 522 ms | 849 | $0.204 | 0 |
| first | clef-flash | 65 | 59 | 58 | 5 | 2 | 7 of 13 | 0 | 361 / 737 ms | 849 | $0.032 | 0 |
| second | clef | 24 | 24 | 22 | 2 | 0 | 4 of 6 | 0 | 200 / 370 ms | 847 | $0.203 | 0 |
| second | clef-flash | 24 | 22 | 18 | 5 | 1 | 0 of 6 | 0 | 395 / 896 ms | 847 | $0.032 | 0 |
| **fresh** | **clef** | 18 | 17 | 14 | 4 | 0 | 1 of 3 | 0 | 198 / 497 ms | 848 | $0.204 | 0 |
| **fresh** | **clef-flash** | 18 | 17 | 15 | 3 | 0 | 0 of 3 | 0 | 347 / 591 ms | 848 | $0.032 | 0 |

Right per label, all three sets together (107 mails):

| Model | Kunder | Uppdrag | Kandidater | Möten | Ekonomi | Aviseringar | Nyhetsbrev | Säljmail | No label | All |
|---|---|---|---|---|---|---|---|---|---|---|
| clef | 11/15 | 11/12 | 8/11 | 9/10 | 10/12 | 13/13 | 11/11 | 9/9 | 14/14 | 96/107 |
| clef-flash | 10/15 | 11/12 | 10/11 | 9/10 | 12/12 | 10/13 | 7/11 | 8/9 | 14/14 | 91/107 |

- **Outcome right** counts a mail that got its expected label, or correctly got none. Every clef miss is a mail left unsure, never a wrong label.
- **Moved** is out of the mails that may leave the inbox: notifications and newsletters from senders the CRM does not know.
- **Cost** is tokens per mail times the listed price, $0.24 and $0.038 per million input tokens.
- **Latency** is the whole HTTPS round trip from a machine in Sweden.
- **429s** is at about 1,100 requests a minute, five at a time.

### What the runs showed

1. **Swedish works.** English instructions gave the same result as Swedish ones on the first set.
2. **clef gave no wrong label and moved no mail wrongly,** on any set, with these settings. On the fresh set it left 4 of 15 labelled mails unsure, though its top choice was right for 17 of 18. So the label threshold is cautious, not wrong.
3. **Clef's probabilities stop near 0.93.** The design's thresholds, 0.75 and 0.90, left a third of the mails unsure and moved 2 of 13. They are now 0.60 and 0.80.
4. **Tidying is cautious on unseen mail.** clef moved 10 of 13 on the first set but 5 of 9 on the two later ones. Bulk mail scored at most 0.07 on "a person wrote this to me", so that question is a strong second check.
5. **Label descriptions are the lever.** With the first descriptions, clef gave 3 wrong labels in the second set, each an overlap between who and what: a customer writing about an interview, a candidate answering about an opportunity, a school moving a parents' meeting. The clearer descriptions removed them, and the fresh set, built on such overlaps, got none wrong.
6. **clef over clef-flash.** Over all 107 mails clef got 96 right with 0 wrong labels and moved 15 of 22. clef-flash got 91 right with 3 wrong labels and moved 7 of 22. On the fresh set alone the two are level. clef-flash was not faster from here.
7. **Reading more of the mail did not pay.** With the first descriptions, asking again with the mail text labelled 52 of 57 against 50 with the snippet, for half as many tokens again. It was removed. Sortera reads no mail body. These mails are short, so this needs a second look on real mail.
8. **Rate limit:** none in normal use. Sent all at once, clef answered 894 of 1,000 and clef-flash 298 of 1,000; the rest got 429.
9. **A used-up allowance looks like a rate limit.** On the free plan the 10,000 neurons a day ran out during these runs. Cloudflare answers that with a 429 and code 4006. `paced` in `src/clef.ts` stops on it at once, and waits out any other 429. The account is on Workers Paid since 10 December.

## Keeping processing in the EU

Workers AI cannot be pinned to the EU. The cheapest EU path known is the open clef-flash weights on one rented 24 GB GPU: roughly €200 a month on a dedicated GPU server in Germany or Finland, or $650 to $850 a month for an AWS GPU instance kept on in eu-north-1. Those prices are from memory, not checked. The larger clef needs a far bigger GPU, at several thousand a month. On Workers AI the same work costs under a dollar a month.
