# Sortera

Sortera labels and tidies a person's Gmail with Cloudflare's decision model Clef. This slice previews a mailbox: it reads the latest mails' headers and Gmail's snippet, decides a label for each, and says what it would do. It cannot change Gmail and reads no mail body. The source holds no call that could, and tests fail if one appears.

It is written in Rust and is the small reference for Shebang's other Rust servers. The conventions are in `rust-architecture.md` and the product design in `mail-organizer-design.md`, both kept outside this repository for now.

## Run it

```sh
mise install
mise run check   # format, lints, tests and the size budget; needs no network and no account
mise run eval    # the fixture mails through the real Clef; prints the results table
```

- `mise run eval` reads `CLOUDFLARE_ACCOUNT_ID` and `CLOUDFLARE_API_TOKEN` from the environment, or from the file `SORTERA_ENV` names, by default `~/private/sortera/cloudflare.env`.
- `--model clef` or `SORTERA_MODEL=clef` runs one model. `--sets fresh` runs one set. `--bare` strips the bulk-mail headers from every fixture. `--fresh-answers` ignores the answers cached under `target/`.
- The server reads its settings from the environment: `SORTERA_LISTEN`, `GMAIL_ACCESS_TOKEN`, `CLOUDFLARE_ACCOUNT_ID`, `CLOUDFLARE_API_TOKEN`, and optionally `GMAIL_API_URL`, `CLOUDFLARE_API_URL` and `SCOPE_CONTEXT_URL`. A secret may come as `NAME_FILE`.

## What is here

| File | What it holds |
|---|---|
| `src/domain.rs` | The types, the default labels and rules, `settle()` and `decide()`: pure functions from facts and answers to a decision |
| `src/gmail.rs` | A read-only Gmail client, and what the headers say about a mail |
| `src/clef.rs` | The state and the questions sent to Clef, and its answer |
| `src/pace.rs` | Waits out a rate limit; stops at once on a used-up daily allowance |
| `src/work.rs` | `preview()` |
| `src/ops.rs` | One definition per operation, served as MCP 2026-07-28 tools and as `POST /api/<name>` |
| `src/api.rs` | The operations `config.get` and `preview`, and the refusal codes |
| `src/main.rs` | Settings from the environment, then serve |
| `tests/it/` | One test binary. A local server fakes Gmail's, Clef's and Scope's wire formats |
| `examples/eval.rs` | Measures Clef on 107 synthetic mails in three sets |

## How a mail gets its label

1. **Headers and the CRM speak first.** They settle what they can, and the model is not asked about it.
   - The CRM says a sender is a customer, a prospect, a candidate or a colleague. A partner narrows the question to two answers.
   - `Auto-Submitted` or a no-reply address makes the sender a service. The mailbox's own domain makes them a colleague.
   - A calendar file in the headers makes the mail a meeting, with no model call at all.
   - `List-Id`, `List-Unsubscribe` and `Precedence: bulk` mark bulk mail.
2. **Clef answers up to three questions in one call:** who sent it, what it is, and whether the reader needs to read or act on it.
3. **A rule table gives the label.** Each rule matches on who and what, and the first match wins. The table is data in the configuration, so a mailbox or an agent can change it.

   | Who | What | Label |
   |---|---|---|
   | private | any | none |
   | any | meeting | Möten |
   | colleague | any | none |
   | any | newsletter | Nyhetsbrev |
   | any | notification | Aviseringar |
   | customer | any | Kunder |
   | any | invoice | Ekonomi |
   | candidate | any | Kandidater |
   | any | profile | Kandidater |
   | broker | any | Uppdrag |
   | any | assignment | Uppdrag |
   | any | pitch | Säljmail |

4. **A mail leaves the inbox only when all of this holds:** its label is set to move mail, the CRM does not know the sender, it is not a reply, and there is proof it is bulk. Proof is a bulk header, a no-reply address, or a sender the model is sure is a service. A newsletter with none of those may still leave if the reader clearly does not need it.

**An answer below the model's floor is not used.** The floors sit beside the model choice in `Model::limits()`.

## Results on synthetic mail, 10 December 2026

No real mailbox was read. Every mail is made up, in Swedish and English, with the label a seller would expect. There are three sets: 65, 24 and 18 mails.

**Read these numbers as tuned, not blind.** The questions and the rule table were shaped while looking at all three sets. The floors were fitted on the first set only. The honest grade is a set written by someone else.

Full preview path, fresh Clef answers, the settings in this repository:

| Mails | Model | Count | Outcome right | Left unsure | Wrong label | Moved | Wrongly moved | Latency p50 / p95 | Tokens per mail | Cost per 1,000 |
|---|---|---|---|---|---|---|---|---|---|---|
| first | clef-flash | 65 | 63 | 2 | 0 | 13 of 13 | 0 | 131 / 221 ms | 766 | $0.029 |
| first | clef | 65 | 63 | 2 | 0 | 13 of 13 | 0 | 177 / 387 ms | 766 | $0.184 |
| second | clef-flash | 24 | 24 | 0 | 0 | 6 of 6 | 0 | 136 / 277 ms | 788 | $0.030 |
| second | clef | 24 | 24 | 0 | 0 | 6 of 6 | 0 | 216 / 358 ms | 788 | $0.189 |
| fresh | clef-flash | 18 | 18 | 0 | 0 | 3 of 3 | 0 | 127 / 454 ms | 733 | $0.028 |
| fresh | clef | 18 | 18 | 0 | 0 | 3 of 3 | 0 | 172 / 487 ms | 733 | $0.176 |

All 107 mails, against the targets and against the earlier setup:

| Setup | Model | Outcome right | Left unsure | Wrong label | Movable mails moved | Wrongly moved |
|---|---|---|---|---|---|---|
| Target | both | at least 97 % | at most 3 % | | at least 90 % | 0 |
| **Now: facts, who and what, rule table** | **clef-flash** | **105 (98.1 %)** | **2 (1.9 %)** | **0** | **22 of 22** | **0** |
| | **clef** | **105 (98.1 %)** | **2 (1.9 %)** | **0** | **22 of 22** | **0** |
| The same with bulk headers stripped | clef-flash | 104 (97.2 %) | 3 (2.8 %) | 0 | 20 of 22 (91 %) | 0 |
| | clef | 107 (100 %) | 0 | 0 | 22 of 22 | 0 |
| Before: one label question with a threshold | clef-flash | 91 (85 %) | 13 (12 %) | 3 | 7 of 22 | 0 |
| | clef | 96 (90 %) | 11 (10 %) | 0 | 15 of 22 | 0 |

Right per label, all 107 mails:

| Model | Kunder | Uppdrag | Kandidater | Möten | Ekonomi | Aviseringar | Nyhetsbrev | Säljmail | No label |
|---|---|---|---|---|---|---|---|---|---|
| clef-flash | 14/15 | 11/12 | 11/11 | 10/10 | 12/12 | 13/13 | 11/11 | 9/9 | 14/14 |
| clef | 15/15 | 12/12 | 11/11 | 9/10 | 11/12 | 13/13 | 11/11 | 9/9 | 14/14 |

- **Outcome right** counts a mail that got its expected label, or correctly got none. **Left unsure** is a mail that should have a label and got none.
- **Moved** is out of the mails that may leave the inbox: notifications and newsletters from senders the CRM does not know.
- **Cost** is tokens per mail times the listed price, $0.24 and $0.038 per million input tokens. **Latency** is the HTTPS round trip from a machine in Sweden.
- No call was rate limited, at five at a time.

### The floors, and how they were chosen

| Floor | clef-flash | clef | How |
|---|---|---|---|
| A "who" answer counts from | 0.70 | 0.70 | On the first set any value from 0.60 to 0.80 gives clef-flash the same outcome, and 0.60 to 0.70 gives clef the same. 0.70 is inside both |
| A "what" answer counts from | 0.65 | 0.57 | Midway between the highest answer that gives a wrong label and the lowest answer a right label needs: 0.62 and 0.66 for clef-flash, 0.54 and 0.64 for clef |
| Without bulk headers, a newsletter leaves when "the reader needs this" is at most | 0.30 | 0.30 | Newsletters scored at most 0.15. Private mass mail, such as a preschool's letter, scored 0.49 and up |

### What to know before trusting the numbers

1. **clef-flash's "what" floor sits in a gap of 0.04.** One unseen mail can fall on the wrong side. clef's gap is 0.10.
2. **Every movable fixture carries a bulk header,** as real bulk mail does. The stripped run shows the model-only path: clef-flash then moves 20 of 22.
3. **The four misses:** an unknown company asking for help (clef-flash is unsure who it is), a portal's digest of assignments, a booking service's notice and an approved expense. Each got no label, never a wrong one.
4. **The calendar signal is not checked against real Gmail.** It reads `Content-Type`, `Content-Class` and `Sender`. Whether Gmail's metadata shows a calendar part there needs one look at a real mailbox. Until then the model recognises meeting mail, 19 of 20 times here.
5. **A question about "many recipients" was tried and removed.** Newsletters without list headers scored 0.25 to 0.36 on it, so it proved nothing.
6. **Labels described in free text are not built.** A label today is a row in the rule table. A label that only a description can define needs one more question, and comes with the settings page.

## Size, build and runtime

| | Rust, this commit | TypeScript, before |
|---|---|---|
| Source lines | 1,290 in 9 files | 498 in 5 files |
| Test and tool lines | 1,052 | 631 |
| Direct dependencies | 10 | 2, on Node with 18 packages installed |
| Cold debug build | 86 s | none |
| One-line edit, debug | 2.6 s | none |
| Cold release build | 154 s | none |
| Release binary | 9.7 MB | none |
| Memory at idle | 8.7 MB | 159 MB |
| Memory after 200 previews of 65 mails, 8 at a time | 19.7 MB | 267 MB |
| CPU per preview of 65 mails | 5.0 ms, with 133 real HTTP calls | 9.2 ms, with none |
| CPU at idle, 10 s | 0 ms | not measured |

- **Builds** were timed with the compile cache off and six jobs, on a machine other builds were loading. They are upper bounds.
- **Memory and CPU** are of the release server answering `preview` over MCP. Gmail, Clef and Scope were a local fake over real HTTP. The TypeScript server had its fakes in process, which favours it.
- **800 previews of 107 mails, 16 at a time,** took 1.7 s and peaked at 33 MB.
- **An independent client works:** Effect's MCP client lists the tools and runs `preview` against this server.
- **The line count doubled, from 1,129 to 2,342.** About 350 source lines are new behaviour: header facts, the two questions, the rule table, the HTTP adapter and the server binary. The rest is what Effect's libraries supplied in TypeScript and Rust writes out: wire types, errors, pacing and the operation adapter.
- **Budget:** 3,000 source lines for the finished product, held by a test.

## Keeping processing in the EU

Workers AI cannot be pinned to the EU. The cheapest EU path known is the open clef-flash weights on one rented 24 GB GPU: roughly €200 a month on a dedicated GPU server in Germany or Finland, or $650 to $850 a month for an AWS GPU instance kept on in eu-north-1. Those prices are from memory, not checked. On Workers AI the same work costs under a dollar a month. With clef-flash as the default, the self-hosted model would be the same one.
