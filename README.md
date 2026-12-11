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
| `src/domain.rs` | The types, `settle()` and `decide()`: pure functions from facts and answers to a decision |
| `src/defaults.rs` | The default labels and rule table |
| `src/gmail.rs` | A read-only Gmail client, and what the headers say about a mail |
| `src/clef.rs` | The state and the questions sent to Clef, and its answer |
| `src/pace.rs` | Waits out a rate limit; stops at once on a used-up daily allowance |
| `src/work.rs` | `preview()` |
| `src/ops.rs` | One definition per operation, served as MCP 2026-07-28 tools and as `POST /api/<name>` |
| `src/api.rs` | The operations `config.get` and `preview`, and the refusal codes |
| `src/main.rs` | Settings from the environment, then serve |
| `tests/it/` | One test binary. A local server fakes Gmail's, Clef's and Scope's wire formats |
| `examples/eval.rs` | Measures Clef on 185 synthetic mails in five sets |

## How a mail gets its label

1. **Headers and the CRM speak first.** They settle what they can, and the model is not asked about it.
   - The CRM says a sender is a customer, a prospect, a candidate or a colleague. A partner narrows the question to two answers.
   - `Auto-Submitted` or a no-reply address makes the sender a service. The mailbox's own domain makes them a colleague.
   - A calendar file in the headers makes the mail a meeting, with no model call at all.
   - `List-Id`, `List-Unsubscribe` and `Precedence: bulk` mark bulk mail.
   - A reply is `In-Reply-To`, or a subject starting with Re: or Sv:, on mail that is not bulk or automatic. A code host's "Re: [repo] …" notice is not a reply.
   - A reply is a written answer, so "calendar message" is not offered for it. A known customer is not offered "inquiry", since both mean Kunder.
2. **Clef answers up to six questions in one call.**
   - Who sent it, and what kind of mail it is.
   - Four yes/no questions, each on its own: is it money paperwork, is it about recruiting, does the reader need it, and must the reader see it at once.
3. **Money and recruiting are asked apart because they cut across kinds.** A bank notice is a notification *and* money. Asked as one choice, "notification" won, and the mail left the inbox. Asked apart, money mail scores 0.82 or more and everything else 0.23 or less.
   **"Must see it at once" is asked apart for the same reason.** A sign-in code, a security notice or a shared document is a notification, and a notification label moves mail. The question lists the kinds: a one-time code or a link to verify an address, a changed password, login, admin or security setting, an action required to keep a service working, a new document from an insurer, a bank or an authority, and new access to a shared document. The "does the reader need it" answer could not carry this: clef-flash gave sign-in codes 0.02 to 0.17, and clef gave a routine mention 0.88. Asked apart, mail of these kinds scored 0.63 and up on both models, and mail that may move scored 0.54 and down.
4. **A rule table gives the label.** Each rule matches on who and what, and the first match wins. The table is data in the configuration, so a mailbox or an agent can change it.

   | Who | What | Label |
   |---|---|---|
   | private | any | none |
   | any | money paperwork | Ekonomi |
   | any | meeting | Möten |
   | colleague | recruiting | Kandidater |
   | any | newsletter | Nyhetsbrev |
   | any | notification | Aviseringar |
   | colleague | any | none |
   | customer | assignment, when clear | Uppdrag |
   | customer | any | Kunder |
   | candidate | any | Kandidater |
   | any | recruiting | Kandidater |
   | broker | any | Uppdrag |
   | any | assignment | Uppdrag |
   | any | inquiry | Kunder |
   | any | pitch | Säljmail |
   | any | conversation | none |

   **Mail from the mailbox's own domain gets a label, and never leaves the inbox by itself.** A newsletter or a notification from a colleague gets Nyhetsbrev or Aviseringar like any other. Everything else from a colleague gets no label. Whatever its label, mail from the own domain stays, held as `internal`. The first real mailbox had 19 of its 31 unsure mails from its own domain, all round or automated mail, so a label helps. But a colleague's mail is what a seller reads first, and the model cannot always tell a round mail from a colleague writing to them. A wrong label there is cheap to ignore. A wrong move is not.

5. **A mail leaves the inbox only when all of this holds:**
   - its label is set to move mail;
   - the model does not say the reader must see it at once;
   - it is not money, by a lower bar than the one for the label;
   - the CRM does not know the sender;
   - it is not from the mailbox's own domain;
   - it is not a reply, unless a service sent it;
   - there is proof it is bulk: a bulk header or a no-reply address, or two answers that agree. A notification is proven when the model also says a service sent it. A newsletter is proven when the model also says the reader does not need it.

**An answer below its floor is not used.** The floors sit beside the model choice in `Model::limits()`.

## What a decision says

- `outcome` is `labelled` when a rule gave a label, `alone` when a rule says to leave the mail alone, and `undecided` when no rule matched because an answer fell below its floor. Private mail, a colleague's own mail and a conversation between people are left alone on purpose. Both `alone` and `undecided` mean no label, and the mail stays in the inbox.
- `held` says why a mail with a moving label stays: `now`, `money`, `known`, `internal`, `reply` or `unproven`, checked in that order.

## Results, 11 December 2026

Every mail in these tables is made up, in Swedish and English.

### Blind grades

Independent agents wrote the mails and graded each commit. I never saw the mails, only the classes of failure.

| Unseen mail | Model | Outcome right | Left unsure | Wrongly moved | Movable mail moved |
|---|---|---|---|---|---|
| Target | both | at least 97 % | at most 3 % | 0 | at least 90 % |
| Grade 1, 82 mails, first Rust commit | clef-flash | 84 % | 8.5 % | 1 | 86 % |
| | clef | 88 % | 4.9 % | 2 | 100 % |
| Grade 2, 80 mails, by another author and model family | clef-flash | 92.5 % | 3.75 % | 0 | 82 % |
| | clef | 95.0 % | 2.5 % | 0 | 94 % |

Grade 2 named three causes: automatic notices with a "Re:" subject were treated as replies and never moved, clef-flash hesitated on clear bulk mail without headers, and a customer's formal call-off got Kunder. Commit a4ac2b0 changed the setup for each.

### The first real mailbox

On 11 December the commit before this one previewed 200 mails from a real mailbox, with clef and no CRM. 169 got a label, 31 none, and 140 would have left the inbox. At least 19 of the 140 were mail the person must see at once, of the kinds above. 19 of the 31 without a label were round or automated mail from the mailbox's own domain. This commit is built against those kinds. The mails were not read.

### This commit on my own sets

**These numbers are tuned, not blind.** I wrote the mails, and the questions were shaped on them. The `classes` set holds 35 mails written for the named causes, from their description only. The `attention` set holds 43 mails written for the first real mailbox's kinds of failure, with their hard neighbours: advertising that says "action required", a sign-in code inside an advertisement, a newsletter from the own domain and a colleague writing about a document.

| Mails | Model | Count | Outcome right | Undecided | Left alone | Wrong label | Moved | Wrongly moved | Tokens per mail | Cost per 1,000 |
|---|---|---|---|---|---|---|---|---|---|---|
| first | clef-flash | 65 | 61 | 1 | 5 | 3 | 9 of 11 | 0 | 1,202 | $0.046 |
| first | clef | 65 | 62 | 2 | 6 | 1 | 11 of 11 | 0 | 1,202 | $0.289 |
| second | clef-flash | 24 | 24 | 0 | 3 | 0 | 5 of 5 | 0 | 1,223 | $0.046 |
| second | clef | 24 | 23 | 0 | 3 | 1 | 5 of 5 | 0 | 1,223 | $0.294 |
| fresh | clef-flash | 18 | 18 | 0 | 3 | 0 | 3 of 3 | 0 | 1,172 | $0.045 |
| fresh | clef | 18 | 18 | 0 | 3 | 0 | 3 of 3 | 0 | 1,172 | $0.281 |
| classes | clef-flash | 35 | 35 | 0 | 0 | 0 | 11 of 13 | 0 | 1,193 | $0.045 |
| classes | clef | 35 | 35 | 0 | 0 | 0 | 11 of 13 | 0 | 1,193 | $0.286 |
| attention | clef-flash | 43 | 35 | 5 | 2 | 3 | 8 of 11 | 0 | 1,207 | $0.046 |
| attention | clef | 43 | 40 | 0 | 4 | 3 | 11 of 11 | 0 | 1,207 | $0.290 |
| **all** | **clef-flash** | 185 | **173 (93.5 %)** | **6 (3.2 %)** | 13 | 6 | **36 of 43 (84 %)** | **0** | | |
| **all** | **clef** | 185 | **178 (96.2 %)** | **2 (1.1 %)** | 16 | 5 | **41 of 43 (95 %)** | **0** | | |

- **Outcome right** counts a mail that got its expected label, or correctly got none, and was not undecided. **Undecided** is a mail no rule could decide, whatever was expected. **Left alone** is a mail a rule left without a label on purpose; it is counted as right or wrong as well.
- **Moved** is out of the mails that may leave the inbox: notifications and newsletters from senders the CRM does not know, not from the own domain, and not of a kind the reader must see at once.
- **On the attention set,** the commit before this one moved 18 (clef-flash) and 21 (clef) of the 22 mails the reader must see at once, and clef also moved one from the own domain. This commit moves none.
- **The five unsure on attention with clef-flash** all stay in the inbox: two sign-in or verify mails read as pitches, an insurer's document notice, and two conversations it could not place.
- **Latency** is about 200 to 300 ms a call, and no call was rate limited.

**Against the commit before, on the four older sets:**

| | clef-flash before | clef-flash now | clef before | clef now |
|---|---|---|---|---|
| Outcome right | 139 | 138 | 139 | 138 |
| Unsure, now undecided | 1 | 1 | 1 | 2 |
| Moved | 34 of 35 | 28 of 32 | 35 of 35 | 30 of 32 |
| Wrongly moved | 0 | 0 | 0 | 0 |
| Tokens per mail | 966 to 1,017 | 1,172 to 1,223 | the same | the same |

- **Four expectations changed.** A sign-in alert, a verification code and a changed password (`a3`, `a4`, `h14`) counted as movable. They are the real mailbox's first kind of failure, so they must now stay. A colleague's round summary to the sales team (`x3`) expected no label, and under the own-domain rule it expects Nyhetsbrev.
- **Fewer moves, on purpose.** "Must see it at once" also holds four notifications that the old sets count as movable: two expiring share links (0.40 to 0.54), a comment on a document (0.43, clef-flash) and a failed deploy (0.37, clef). A floor of 0.5 would move all but one and still keep 0.13 between it and the lowest mail that must stay. I chose 0.3 because these mails are mine and real mail may score lower, and a wrongful move is the one failure this product may not have.
- **One more wrong label on clef-flash:** IT support writing "your new laptop is ready" now gets Aviseringar, since a colleague's notification has a label. It stays in the inbox.
- **One more undecided on clef:** a broker's assignment at 0.49, against a floor of 0.50. The added question moves the other answers a little.
- **Cost:** still one Clef call a mail, and none for a calendar message. The new question adds about 200 tokens a mail, a fifth more: $0.29 instead of $0.24 per 1,000 mails with clef, and $0.046 instead of $0.038 with clef-flash.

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
| The reader must see it at once, which holds a mail, from | 0.30 for both | Mail of those kinds scored 0.63 and up, mail that may move 0.54 and down. Set low on purpose, so a mail in doubt stays |

### What to know before trusting the numbers

1. **Expect a lower blind grade than these tables.** The gaps so far were 14 and then 5 points. Named causes are fixed in the setup, which has carried over each time. Causes nobody has named yet will not be.
2. **The customer call-off rule is the weakest fix.** clef-flash separates a call-off from a customer's request for a quote by only 0.10, on two fixtures. A wrong answer there swaps Kunder and Uppdrag, and never moves a mail.
3. **A separate yes/no question for assignments was tried and dropped.** It scored a call-off 0.97 and ordinary customer inquiries 0.82 to 0.93, so it could not tell them apart.
4. **Sales pitch against newsletter is still one choice,** and so is a broker's request against a customer's when the CRM knows neither.
5. **The calendar signal is not checked against real Gmail.** It reads `Content-Type`, `Content-Class` and `Sender`.
6. **Labels described in free text are not built.** A label is a row in the rule table.
7. **"Must see it at once" is tuned on my own 43 mails.** Real codes and notices, in other languages or buried in longer text, may score lower. The next real preview should count `held: now` against the 19 known cases.

## Size, build and runtime

| | Rust, this commit | TypeScript, before |
|---|---|---|
| Source lines | 1,413 in 10 files | 498 in 5 files |
| Test and tool lines | 1,260 | 631 |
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
