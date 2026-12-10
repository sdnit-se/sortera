# Sortera

Sortera labels and tidies a person's Gmail with Cloudflare's decision model Clef. This slice previews a mailbox: it reads the latest mails' headers and Gmail's snippet, decides a label for each, and says what it would do. It cannot change Gmail and reads no mail body. The source holds no call that could, and tests fail if one appears.

It is written in Rust and is the small reference for Shebang's other Rust servers. The conventions are in `rust-architecture.md` and the product design in `mail-organizer-design.md`, both kept outside this repository for now.

## Run it

```sh
mise install
mise run check   # format, lints, tests and the size budget; needs no network and no account
mise run eval    # the fixture mails through the real Clef; prints the results table
```

- `mise run eval` reads `CLOUDFLARE_ACCOUNT_ID` and `CLOUDFLARE_API_TOKEN` from the environment, or from the file `SORTERA_ENV` names.
- `--model clef` or `SORTERA_MODEL=clef` runs one model. `--sets classes` runs one set. `--bare` strips the bulk-mail headers from every fixture. `--fresh-answers` ignores the answers cached under `target/`.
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
| `examples/eval.rs` | Measures Clef on 142 synthetic mails in four sets |

## How a mail gets its label

1. **Headers and the CRM speak first.** They settle what they can, and the model is not asked about it.
   - The CRM says a sender is a customer, a prospect, a candidate or a colleague. A partner narrows the question to two answers.
   - `Auto-Submitted` or a no-reply address makes the sender a service. The mailbox's own domain makes them a colleague.
   - A calendar file in the headers makes the mail a meeting, with no model call at all.
   - `List-Id`, `List-Unsubscribe` and `Precedence: bulk` mark bulk mail.
   - A reply is `In-Reply-To`, or a subject starting with Re: or Sv:, on mail that is not bulk or automatic. A code host's "Re: [repo] …" notice is not a reply.
   - A reply is a written answer, so "calendar message" is not offered for it. A known customer is not offered "inquiry", since both mean Kunder.
2. **Clef answers up to five questions in one call.**
   - Who sent it, and what kind of mail it is.
   - Three yes/no questions, each on its own: is it money paperwork, is it about recruiting, does the reader need it.
3. **Money and recruiting are asked apart because they cut across kinds.** A bank notice is a notification *and* money. Asked as one choice, "notification" won, and the mail left the inbox. Asked apart, money mail scores 0.82 or more and everything else 0.23 or less.
4. **A rule table gives the label.** Each rule matches on who and what, and the first match wins. The table is data in the configuration, so a mailbox or an agent can change it.

   | Who | What | Label |
   |---|---|---|
   | private | any | none |
   | any | money paperwork | Ekonomi |
   | any | meeting | Möten |
   | colleague | recruiting | Kandidater |
   | colleague | any | none |
   | any | newsletter | Nyhetsbrev |
   | any | notification | Aviseringar |
   | customer | assignment, when clear | Uppdrag |
   | customer | any | Kunder |
   | candidate | any | Kandidater |
   | any | recruiting | Kandidater |
   | broker | any | Uppdrag |
   | any | assignment | Uppdrag |
   | any | inquiry | Kunder |
   | any | pitch | Säljmail |

5. **A mail leaves the inbox only when all of this holds:**
   - its label is set to move mail;
   - it is not money, by a lower bar than the one for the label;
   - the CRM does not know the sender;
   - it is not a reply, unless a service sent it;
   - there is proof it is bulk: a bulk header or a no-reply address, or two answers that agree. A notification is proven when the model also says a service sent it. A newsletter is proven when the model also says the reader does not need it.

**An answer below its floor is not used.** The floors sit beside the model choice in `Model::limits()`.

## Results, 10 December 2026

No real mailbox was read. Every mail is made up, in Swedish and English.

### Blind grades

Independent agents wrote the mails and graded each commit. I never saw the mails, only the classes of failure.

| Unseen mail | Model | Outcome right | Left unsure | Wrongly moved | Movable mail moved |
|---|---|---|---|---|---|
| Target | both | at least 97 % | at most 3 % | 0 | at least 90 % |
| Grade 1, 82 mails, first Rust commit | clef-flash | 84 % | 8.5 % | 1 | 86 % |
| | clef | 88 % | 4.9 % | 2 | 100 % |
| Grade 2, 80 mails, by another author and model family | clef-flash | 92.5 % | 3.75 % | 0 | 82 % |
| | clef | 95.0 % | 2.5 % | 0 | 94 % |

Grade 2 named three causes: automatic notices with a "Re:" subject were treated as replies and never moved, clef-flash hesitated on clear bulk mail without headers, and a customer's formal call-off got Kunder. This commit changes the setup for each. It has not been graded blind yet.

### This commit on my own sets

**These numbers are tuned, not blind.** I wrote the mails, and the questions were shaped on them. The `classes` set holds 35 mails written for the named causes, from their description only.

| Mails | Model | Count | Outcome right | Left unsure | Wrong label | Moved | Wrongly moved | Tokens per mail | Cost per 1,000 |
|---|---|---|---|---|---|---|---|---|---|
| first | clef-flash | 65 | 62 | 1 | 2 | 12 of 13 | 0 | 996 | $0.038 |
| first | clef | 65 | 63 | 1 | 1 | 13 of 13 | 0 | 996 | $0.239 |
| second | clef-flash | 24 | 24 | 0 | 0 | 6 of 6 | 0 | 1,017 | $0.039 |
| second | clef | 24 | 23 | 0 | 1 | 6 of 6 | 0 | 1,017 | $0.244 |
| fresh | clef-flash | 18 | 18 | 0 | 0 | 3 of 3 | 0 | 966 | $0.037 |
| fresh | clef | 18 | 18 | 0 | 0 | 3 of 3 | 0 | 966 | $0.232 |
| classes | clef-flash | 35 | 35 | 0 | 0 | 13 of 13 | 0 | 987 | $0.037 |
| classes | clef | 35 | 35 | 0 | 0 | 13 of 13 | 0 | 987 | $0.237 |
| **all** | **clef-flash** | 142 | **139 (97.9 %)** | **1 (0.7 %)** | 2 | **34 of 35 (97 %)** | **0** | | |
| **all** | **clef** | 142 | **139 (97.9 %)** | **1 (0.7 %)** | 2 | **35 of 35** | **0** | | |

- **Outcome right** counts a mail that got its expected label, or correctly got none. **Left unsure** is a mail that should have a label and got none.
- **Moved** is out of the mails that may leave the inbox: notifications and newsletters from senders the CRM does not know.
- **Latency** is about 150 to 250 ms a call, and no call was rate limited.
- **The six label misses:** a portal's digest of assignments (unsure on both), a headhunter writing to the seller (Kandidater on both), a bulk offer read as a sales pitch (clef-flash), and a broker's request read as a customer's (clef).

### The floors, and how they were chosen

One run gave every answer. The floors were then set on those answers.

| Floor | Value | How |
|---|---|---|
| A "who" answer counts from | 0.70 | Any value from 0.60 to 0.80 gives the same outcome, for both models |
| A "what" answer counts from | 0.50 | More likely than not. clef-flash gets the same outcome from 0.35 to 0.60 |
| The same, when a second answer agrees | 0.35 | Not fitted. No fixture falls between 0.35 and 0.50. Such a mail gets its label but stays in the inbox |
| Money, for the label | 0.50 | Money mail scored 0.82 and up, everything else 0.23 and down |
| Money, to keep a mail in the inbox | 0.30 | Lower than the label's bar on purpose. The highest movable mail scored 0.16 |
| Recruiting | 0.70 for clef-flash, 0.50 for clef | clef-flash: the same outcome from 0.63 to 0.77. clef: from 0.15 to 0.53 |
| Assignment from a known customer | 0.87 for clef-flash, 0.65 for clef | Midway between the customers' call-offs and their other mail: 0.92 against 0.82 for clef-flash, 0.84 against 0.45 for clef |
| A newsletter is not needed when "the reader needs this" is at most | 0.30 | Newsletters scored at most 0.18, private mass mail 0.52 and up |

### What to know before trusting the numbers

1. **Expect a lower blind grade than 97.9 %.** The gaps so far were 14 and then 5 points. Named causes are fixed in the setup, which has carried over each time. Causes nobody has named yet will not be.
2. **The customer call-off rule is the weakest fix.** clef-flash separates a call-off from a customer's request for a quote by only 0.10, on two fixtures. A wrong answer there swaps Kunder and Uppdrag, and never moves a mail.
3. **A separate yes/no question for assignments was tried and dropped.** It scored a call-off 0.97 and ordinary customer inquiries 0.82 to 0.93, so it could not tell them apart.
4. **Sales pitch against newsletter is still one choice,** and so is a broker's request against a customer's when the CRM knows neither.
5. **The calendar signal is not checked against real Gmail.** It reads `Content-Type`, `Content-Class` and `Sender`.
6. **Labels described in free text are not built.** A label is a row in the rule table.

## Size, build and runtime

| | Rust, this commit | TypeScript, before |
|---|---|---|
| Source lines | 1,372 in 9 files | 498 in 5 files |
| Test and tool lines | 1,160 | 631 |
| Direct dependencies | 10 | 2, on Node with 18 packages installed |
| Cold debug build | 86 s | none |
| One-line edit, debug | 2.6 s | none |
| Cold release build | 154 s | none |
| Release binary | 9.7 MB | none |
| Memory at idle | 8.7 MB | 159 MB |
| Memory after 200 previews of 65 mails, 8 at a time | 19.7 MB | 267 MB |
| CPU per preview of 65 mails | 5.0 ms, with 133 real HTTP calls | 9.2 ms, with none |
| CPU at idle, 10 s | 0 ms | not measured |

- **Build and runtime figures are from the commit before the last decision changes,** which added 82 source lines.
- **Builds** were timed with the compile cache off and six jobs, on a machine other builds were loading. They are upper bounds.
- **Memory and CPU** are of the release server answering `preview` over MCP. Gmail, Clef and Scope were a local fake over real HTTP. The TypeScript server had its fakes in process, which favours it.
- **800 previews of 107 mails, 16 at a time,** took 1.7 s and peaked at 33 MB.
- **An independent client works:** Effect's MCP client lists the tools and runs `preview` against this server.
- **The line count doubled, from 1,129 to 2,532.** About 420 source lines are new behaviour: header facts, the two questions, the rule table, the HTTP adapter and the server binary. The rest is what Effect's libraries supplied in TypeScript and Rust writes out: wire types, errors, pacing and the operation adapter.
- **Budget:** 3,000 source lines for the finished product, held by a test.

## Keeping processing in the EU

Workers AI cannot be pinned to the EU. The cheapest EU path known is the open clef-flash weights on one rented 24 GB GPU: roughly €200 a month on a dedicated GPU server in Germany or Finland, or $650 to $850 a month for an AWS GPU instance kept on in eu-north-1. Those prices are from memory, not checked. On Workers AI the same work costs under a dollar a month. With clef-flash as the default, the self-hosted model would be the same one.
