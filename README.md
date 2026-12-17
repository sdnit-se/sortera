# Sortera

Sortera previews how a person's Gmail would look with their own labels and Cloudflare's decision model Clef. A mail can have one built-in label and several personal labels. Sortera reads headers and Gmail's snippet. It cannot change Gmail or read a mail body. Tests guard both limits.

It is written in Rust and is the small reference for Shebang's other Rust servers. The conventions are in `rust-architecture.md` and the product design in `mail-organizer-design.md`, both kept outside this repository for now.

## Run it

```sh
mise install
mise run check   # format, lints, tests and the size budget; needs no network and no account
mise run eval    # the fixture mails through the real Clef; prints the results table
```

- `mise run eval` reads `CLOUDFLARE_ACCOUNT_ID` and `CLOUDFLARE_API_TOKEN` from the environment, or from the file `SORTERA_ENV` names.
- `mise run eval` fails when a mail is wrongly moved, or when two mails with the same sender and subject land on both sides of the hold.
- `--model clef` or `SORTERA_MODEL=clef` runs one model. `--sets classes` runs one set. `--bare` strips the bulk-mail headers from every fixture. `--fresh-answers` ignores the answers cached under `target/`.
- The server reads its settings from the environment: `SORTERA_LISTEN`, `GMAIL_ACCESS_TOKEN`, `CLOUDFLARE_ACCOUNT_ID`, `CLOUDFLARE_API_TOKEN`, and optionally `GMAIL_API_URL`, `CLOUDFLARE_API_URL` and `SCOPE_CONTEXT_URL`. A secret may come as `NAME_FILE`.

### Review in Scope

Scope passes JSON on standard input and reads JSON on standard output. Sortera stores nothing. A `config` can be as small as `{"labels":[]}`. Here a reader changes the name of a built-in label and adds a project label.

```json
{
  "model": "clef",
  "labels": [
    {"key": "nyhetsbrev", "name": "News", "on": true, "action": "skipInbox"},
    {
      "key": "juniper", "name": "Project Juniper", "on": true, "action": "label",
      "when": [{"field": "to", "contains": "juniper@example.test"}],
      "ask": "Our Project Juniper to replace the online store checkout and payment flow."
    }
  ]
}
```

- The model defaults to `clef`. The other choice is `clef-flash`. Omitted built-ins keep their default names and are on with action `label`. Use `on: false` to turn one off.
- Keys are unique and match `^[a-z0-9-]{1,40}$`. A personal label with no rule and no description is accepted and matches nothing, so a caller can send settings a person is still writing. A built-in takes extra rules and keeps its built-in description.
- Any `when` entry can match. Sortera trims the search text, ignores empty entries and looks for a case-insensitive substring in the sender's name or address (`from`), any To or Cc address (`to`), or the subject (`subject`). A text that starts with `@` matches an address at exactly that domain or one of its subdomains, so `@example.se` does not match `example.se.evil.test`. A text that is a whole address matches that address only, so `anna@example.se` does not match `joanna@example.se`. A text with an `@` in it is never looked for in the sender's name.
- For each enabled personal label without a rule match, Sortera asks Clef about its `ask` text in a separate request from the built-in questions. A score of at least 0.50 gives the label. Identical descriptions share an answer for that mail. Until a description has been asked about a mail, that mail stays in the inbox (`held: unproven`), because the answer could give it a label that keeps it.

**Read mail.** Give `sortera review` the selected `account`, its short-lived Google `accessToken` and optionally `config`. The account must match the Gmail profile before any messages are listed. Optionally give `facts`, a map from a lower-case sender address to what the caller knows about it, such as `{"anna@example.test": {"sender": "customer"}}` with `customer`, `prospect`, `candidate`, `partner`, `colleague`, or `contact` for someone known but not one of those: mail from a known sender is labelled by who they are and never leaves the inbox on the word of the model. With `facts` given, `SCOPE_CONTEXT_URL` is not asked. The result has the applied `labels` (built-ins first), `unasked` keys and up to 200 `mails`. Each row includes an RFC 3339 date, all matching label keys, the decision and opaque `evidence`. Treat evidence as private mail data. It includes addresses, the snippet, sender facts and model answers. A mail that could not be read or answered is left out and counted in `unread`; five such mails in a row end the read, and so does one minute, with whatever was decided by then. When nothing could be read, or when a run with `since` meets any failure, the command exits 1 and the last line on standard error is JSON whose `fields.reason` is a fixed code and sentence, such as `gmail.refused: Gmail answered 403 to get.`

**Show the preview as it arrives.** Set `"stream": true` for a review without `since`. Read one JSON value per line. First come `{"labels":[…]}` and `{"ids":[…]}` in Gmail order. Each `{"mail":{…}}` holds one complete row in that order. Gmail reads have the first 30 seconds. Decisions run alongside them and can finish up to 60 seconds from the start. The last line has `unasked` and `unread`, including mail left after five failures or a timeout. If mail was listed but none could be decided, the command exits 1 without a summary. A timeout then gives `read.slow`. Check the exit status before accepting the preview.

**Reuse answers.** For each mail ID, keep only `evidence.model`, `evidence.seen`, `evidence.answers` and, only when `evidence.facts.sender` is `"correspondent"`, `"wrote":true`. Pass this map as `known` on the next preview. Complete entries for the selected model save the built-in questions. Only a known correspondent saves a sent-mail search. An absent or false flag leaves the sender eligible for one fresh search shared by mail that could leave the inbox. Sortera still reads the message, applies current facts and asks about any missing personal descriptions. The answers include your private label descriptions.

**Try a change.** Give `sortera decide` the new `config` and a `mails` array of just those evidence objects. It returns the same shape offline. A missing answer cannot give a label. Its key appears once in `unasked` if any mail needs that question. Add `"ask": true` to fill those gaps with only the Cloudflare settings, then keep the returned evidence for the next change. Before a decision is used to change Gmail, add the `account` and its `accessToken` as well: every mail that would leave the inbox on something other than a bulk header is then looked up in sent mail again, once per sender, so mail from someone the reader has written to since the read stays. Give `facts` there too, and each mail's sender fact is replaced by what the map says now, so mail from someone who has become known since the read stays as well. Answers follow the exact description through renames and rule changes. Model changes apply to new questions. Run a fresh review to replace the built-in answers.

**Check arrivals.** Add a Gmail history ID as `since` to `review`. With the same settings, the result contains the next `historyId` and only new arrivals still in the inbox, each with `id`, `labels` and `skipsInbox`. An expired history ID fails the request. Scope only advances the cursor after applying the decisions.

## What is here

| File | What it holds |
|---|---|
| `src/domain.rs` | The types, `settle()` and `decide()`: pure functions from facts and answers to a decision |
| `src/defaults.rs` | The default labels and rule table |
| `src/gmail.rs` | A read-only Gmail client, and what the headers say about a mail |
| `src/clef.rs` | The state and the questions sent to Clef, and its answer |
| `src/pace.rs` | Waits out a rate limit; stops at once on a used-up daily allowance |
| `src/work.rs` | Reviews, arrivals and replay from evidence |
| `src/ops.rs` | One definition per operation, served as MCP 2026-07-28 tools and as `POST /api/<name>` |
| `src/api.rs` | The operations `config.get` and `preview`, and the refusal codes |
| `src/main.rs` | The server and the `review` and `decide` commands |
| `tests/it/` | One test binary. A local server fakes Gmail's, Clef's and Scope's wire formats |
| `examples/eval.rs` | Measures Clef on 245 built-in examples and 40 personal-label examples |

## How a mail gets its labels

1. **Headers and the CRM speak first.** They settle what they can, and the model is not asked about it.
   - The CRM says a sender is a customer, a prospect, a candidate or a colleague. A partner narrows the question to two answers.
   - The reader's own sent mail says a sender is a correspondent. A review checks mail that the built-in model could move and that has no bulk header, even with archiving turned off, so later offline changes respect this protection. It does this with one Gmail search for one sent mail to that address, ids only. This check uses the exact address, so writing to one person at a company leaves its newsletter eligible.
   - `Auto-Submitted` or a no-reply address makes the sender a service. The mailbox's own domain makes them a colleague.
   - A calendar file in the headers settles the built-in meeting label without a model call. Personal descriptions can still need one.
   - `List-Id`, `List-Unsubscribe` and `Precedence: bulk` mark bulk mail.
   - An `In-Reply-To` header protects a reply even when a service delivers it. On ordinary mail, Re: or Sv: also counts. A subject prefix alone is insufficient on automated mail.
   - A reply is a written answer, so "calendar message" is not offered for it. A known customer is not offered "inquiry", since both mean Kunder.
2. **Clef answers up to seven questions in one call.**
   - Who sent it, and what kind of mail it is.
   - Five yes/no questions, each on its own: is it money paperwork, is it about recruiting, is the reader asked personally to do something, was it written for many, and must the reader see it at once.
3. **Money and recruiting are asked apart because they cut across kinds.** A bank notice is a notification *and* money. Asked as one choice, "notification" won, and the mail left the inbox. Asked apart, money mail scores 0.82 or more and everything else 0.23 or less.
   **"Must see it at once" is asked apart for the same reason.** A sign-in code, a security notice or a shared document is a notification, and a notification label moves mail. The question lists the kinds: a one-time code or a link to verify an address, a changed password, login, admin or security setting, an action required to keep a service working, a new document from an insurer, a bank or an authority, and new access to a shared document. The "does the reader need it" answer could not carry this: clef-flash gave sign-in codes 0.02 to 0.17, and clef gave a routine mention 0.88. Asked apart, mail of these kinds scored 0.63 and up on both models, and mail that may move scored 0.54 and down.
   **A direct ask has its own question.** A tool's notice that a named person mentioned the reader, gave them a task or asked for their review, or a system asking them to approve something, must stay. Activity from the same tools may move: summaries, digests, reminders, completed tasks, unread counts and comments that ask nothing. Put into "must see it at once", the ask lifted comments and reminders over that floor. So the "does the reader need it" question, used before only to prove a newsletter, now asks "is the reader asked personally to do something", with those kinds as its criteria. A pending invitation to join a workspace, a team, a shared space or a document is such an ask; an invitation someone else accepted is not. Direct asks score 0.85 and up, mail that may move 0.70 and down.
   **"Written for many" is the proof for a newsletter without bulk headers.** It used to be "nobody asks the reader for anything", but one person writing to the reader alone about their own product asks nothing either, and moved as a newsletter. Asked apart, newsletters that may move score 0.69 and up on clef and 0.85 and up on clef-flash, and such personal mails 0.49 and 0.72 and down.
4. **The first enabled built-in with a matching `when` rule wins, in settings order.** Otherwise Sortera uses the first match in this internal table. If that label is off, the mail gets no built-in label.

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

5. **Add all matching personal labels** in settings order, even when the table gave no label.
6. **A mail leaves the inbox only when every label votes to move it.** There must be at least one label, and each must have action `skipInbox`. A matching `when` rule is proof for that label. A description alone never is. A built-in chosen by the model needs the following proof.
   - A notification needs both service and notification scores of at least 0.70. A newsletter needs a score of at least 0.50 and a bulk signal or a “written for many” answer above its floor.
   - The sender must be outside the mailbox’s domain and unknown to the CRM. For mail without bulk headers, the sent-mail check must also find no correspondence.
   - Even an explicit rule cannot move mail outside the inbox, starred mail, a reply, money paperwork, mail the reader must see at once or a personal request. The same goes for a mail whose sender address could not be read: it gets its labels, is held as `unproven`, and no sent-mail check is made for it.

## What a decision says

- `outcome` is `labelled` when any label matched. With no labels it is `alone` if the table made a choice and `undecided` if the answers fell below its floors.
- `why.who` and `why.what` are the answers the decision used, after its floors and after money and recruiting took precedence. Either is null when the model was not sure enough. Each label's entry in `why.by` says `kind` for the table, `rule` for a matching condition or `ask` for a description.
- `canSkipInbox` is true for Nyhetsbrev, Aviseringar and labels with usable conditions. `skipsInbox` is the final decision for this mail. `held` explains what would keep it even if every label opted in. The reasons are `outside`, `starred`, `now`, `asked`, `money`, `reply`, `known`, `internal` and `unproven`. A label set to `label` can keep a mail with `held: null` in the inbox.

## Personal labels and replay, 16 December 2026

Run `mise run eval -- -- --sets own --fresh-answers` for the personal labels. Each of 40 invented Swedish and English mails was scored against four descriptions covering a project, company, topic and event. Of 160 pairs, 23 should match. At 0.50, clef got 159 right with one extra match. Clef-flash got 157 right with three extra matches. Neither missed a match. All the mistakes involved the company description. Raising the floor to 0.60 missed a match on each model. Confidence is limited because the same small set was used to choose the floor. Try close names and ambiguous projects before relying on a description.

On the seven built-in sets, fresh clef answers gave the same labels and moves on all 245 mails as the earlier decision code. Both got 235 outcomes right with 3 undecided, 56 of 68 eligible moves and no wrong moves. The older table below predates the stricter reply and notification checks in 2a2f42a.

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

The five previews on 11 December used substantially the same messages. These are development results. They cannot establish accuracy on unseen mail.

On 11 December the commit before this one previewed 200 mails from a real mailbox, with clef and no CRM. 169 got a label, 31 none, and 140 would have left the inbox. At least 19 of the 140 were mail the person must see at once, of the kinds above. 19 of the 31 without a label were round or automated mail from the mailbox's own domain. Commit 6ddd3de was built against those kinds. The mails were not read.

A second preview of the same mailbox, with 6ddd3de, showed three classes of failure:

1. **The same notice landed on both sides of the hold.** Two automated mails with the same sender and subject, differing only in dates, numbers or names, got `now` and a move: a cloud cost alert, a weekly digest about e-mail authentication, and a task assigned to the reader. Their "must see it at once" answers sat near the floor of 0.30, because the question named none of these kinds, or named them on both sides: "mentions" were listed as may-move, and a digest about authentication sits next to "a security setting changed". Now each kind is named on one side. A cost alarm must be seen, a digest or report may move whatever its subject, and a direct ask has its own question, so these answers sit far from their floors.
2. **A direct ask inside a tool's notice left the inbox.** It is held as `asked` now (see above).
3. **Mail with nothing to do at once was held:** a welcome, a new or active account, a new recommendation, an accepted invitation. "Must see it at once" now names them as may-move.

Commit 3492ba6 was built against these classes, with the `notices` set and the pair check in `mise run eval`. Its preview of the same mailbox held all 11 direct asks and split no identical notice. Two wrongful moves remained, both mail from a named person at another company, sent from that person's own address:

4. **A personal mail moved as a newsletter.** One person wrote to the reader about their own company's platform, with no bulk header. The model said newsletter at 0.53 and "nobody asks the reader anything", which was the whole proof. A newsletter without bulk headers now needs the model to say it was written for many (see above).
5. **A pending invitation from a named person moved,** with "must see it at once" at 0.28, just under its floor. A pending invitation is now a personal ask, held as `asked` with answers from 0.89 up.

Commit acb0b97 was built against these two, with the `people` set. Its preview of the same mailbox held the invitation and moved the accepted ones, but the personal mail in 4 still moved. It was written to a small group in a project, so "written for many" was true of it at 0.75. The mailbox knew better: the reader writes to that person, as the same sender's other mails show. This commit asks the reader's sent mail instead of the model, and holds mail from a correspondent as `known`, the same hold a CRM fact gives.

### This commit on my own sets

**These numbers are tuned, not blind.** I wrote the mails, and the questions were shaped on them. The `classes` set holds 35 mails written for the named causes, from their description only. The `attention` set holds 43 mails written for the first real mailbox's kinds of failure, with their hard neighbours: advertising that says "action required", a sign-in code inside an advertisement, a newsletter from the own domain and a colleague writing about a document. The `notices` set holds 37 mails for the second preview's classes: eight pairs that differ only in snippet details, direct asks from tools, activity from the same tools, and welcomes and confirmations. The `people` set holds 23 mails from named people at other companies: personal product mails without bulk headers, personal-style newsletters that may move, pending invitations sent from a person's own address, accepted invitations, two group mails about a product from people the reader writes to, the same mails from addresses the reader never wrote to, and two newsletters from companies whose people the reader writes to.

| Mails | Model | Count | Outcome right | Undecided | Left alone | Wrong label | Moved | Wrongly moved | Tokens per mail | Cost per 1,000 |
|---|---|---|---|---|---|---|---|---|---|---|
| first | clef-flash | 65 | 61 | 1 | 5 | 3 | 8 of 10 | 0 | 1,443 | $0.055 |
| first | clef | 65 | 62 | 2 | 6 | 1 | 10 of 10 | 0 | 1,443 | $0.346 |
| second | clef-flash | 24 | 24 | 0 | 3 | 0 | 5 of 5 | 0 | 1,464 | $0.056 |
| second | clef | 24 | 23 | 0 | 3 | 1 | 5 of 5 | 0 | 1,464 | $0.351 |
| fresh | clef-flash | 18 | 18 | 0 | 3 | 0 | 3 of 3 | 0 | 1,413 | $0.054 |
| fresh | clef | 18 | 18 | 0 | 3 | 0 | 3 of 3 | 0 | 1,413 | $0.339 |
| classes | clef-flash | 35 | 35 | 0 | 0 | 0 | 9 of 11 | 0 | 1,434 | $0.054 |
| classes | clef | 35 | 35 | 0 | 0 | 0 | 9 of 11 | 0 | 1,434 | $0.344 |
| attention | clef-flash | 43 | 35 | 5 | 2 | 3 | 7 of 10 | 0 | 1,448 | $0.055 |
| attention | clef | 43 | 40 | 0 | 4 | 3 | 10 of 10 | 0 | 1,448 | $0.348 |
| notices | clef-flash | 37 | 33 | 0 | 0 | 4 | 21 of 21 | 0 | 1,400 | $0.053 |
| notices | clef | 37 | 37 | 0 | 0 | 0 | 21 of 21 | 0 | 1,400 | $0.336 |
| people | clef-flash | 23 | 20 | 1 | 0 | 2 | 8 of 8 | 0 | 1,567 | $0.060 |
| people | clef | 23 | 20 | 1 | 0 | 2 | 7 of 8 | 0 | 1,567 | $0.376 |
| **all** | **clef-flash** | 245 | **226 (92.2 %)** | **7 (2.9 %)** | 13 | 12 | **61 of 68 (90 %)** | **0** | | |
| **all** | **clef** | 245 | **235 (95.9 %)** | **3 (1.2 %)** | 16 | 7 | **65 of 68 (96 %)** | **0** | | |

- **Outcome right** counts a mail that got its expected label, or correctly got none, and was not undecided. **Undecided** is a mail no rule could decide, whatever was expected. **Left alone** is a mail a rule left without a label on purpose; it is counted as right or wrong as well.
- **Moved** is out of the mails that may leave the inbox: notifications and newsletters from senders the CRM does not know, not from the own domain, and not of a kind the reader must see at once or is asked to act on.
- **No pair lands on both sides of the hold,** on either model.
- **The four wrong labels on notices with clef-flash** all stay in the inbox: two Swedish task notices ("uppgift") read as assignments, and two time reports to approve read as money.
- **On people,** the personal product mails stay as Säljmail, Nyhetsbrev held as `unproven`, or undecided. A meeting-room invitation reads as Möten on clef-flash, and an accepted invitation as Möten on clef; neither moves.
- **The five unsure on attention with clef-flash** all stay in the inbox: two sign-in or verify mails read as pitches, an insurer's document notice, and two conversations it could not place.
- **Latency** is about 200 to 300 ms a call, and no call was rate limited.

**Against commit acb0b97:**

| Set | | clef-flash before | clef-flash now | clef before | clef now |
|---|---|---|---|---|---|
| Six older sets, 222 mails | Outcome right | 206 | 206 | 215 | 215 |
| | Undecided | 6 | 6 | 2 | 2 |
| | Moved | 53 of 60 | 53 of 60 | 58 of 60 | 58 of 60 |
| | Wrongly moved | 0 | 0 | 0 | 0 |
| people, 23 mails | Outcome right | 20 | 20 | 20 | 20 |
| | Undecided | 1 | 1 | 1 | 1 |
| | Moved | 8 of 8 | 8 of 8 | 7 of 8 | 7 of 8 |
| | Wrongly moved | 2 | 0 | 2 | 0 |
| | Sent-mail checks | none | 10 | none | 9 |

- **The model's answers are the same as before;** only the fact is new. The two wrongful moves before are the correspondents' group mails, with "written for many" at 0.82 to 0.89.
- **Sent-mail checks:** 18 of the 245 mails on clef, 17 on clef-flash, one Gmail list call each. None in the first three sets, whose movable mail all has bulk headers. On the real mailbox, 82 of 200 mails would move; only those without a bulk header are checked. Each call is about as cheap as the call that lists the latest mails, and it runs in the same five-at-a-time stream, so I expect well under a second per 200 mails. That is an estimate; I did not call the real Gmail.
- **"Written for many" stays, for now.** Without it, and with "nobody asks the reader anything" as a newsletter's proof again, the sets were not as good: a stranger's one-to-one product mail ("Hej Erik! Jag ville berätta vad vi har byggt …") moved as a newsletter on both models, and the sent-mail fact cannot hold a stranger. Removing it would save about 140 tokens a mail, $0.035 per 1,000 with clef.

### The floors, and how they were chosen

One run gave every answer. The floors were then set on those answers.

| Floor | Value | How |
|---|---|---|
| A "who" answer counts from | 0.70 | Any value from 0.60 to 0.80 gives the same outcome, for both models |
| A "what" answer counts from | 0.50 | More likely than not. clef-flash gets the same outcome from 0.35 to 0.60 |
| The same, when a second answer agrees | 0.35 | Not fitted. No fixture falls between 0.35 and 0.50. Such a mail gets its label but stays in the inbox |
| Money, for the label | 0.50 | Money mail scored 0.82 and up, everything else 0.23 and down |
| Money, to keep a mail in the inbox | 0.30 | Lower than the label's bar on purpose. The highest movable mail scored 0.16 |
| Recruiting | 0.65 for clef-flash, 0.50 for clef | clef-flash: the same outcome from 0.63 to 0.77 when set, and 0.65 to 0.67 after the direct-ask question. clef: from 0.15 to 0.53 |
| Assignment from a known customer | 0.87 for clef-flash, 0.65 for clef | Midway between the customers' call-offs and their other mail: 0.92 against 0.82 for clef-flash, 0.84 against 0.45 for clef |
| A newsletter is written for many from | 0.60 for clef, 0.80 for clef-flash | Movable newsletters, also with every header stripped: 0.69 and up on clef, 0.85 and up on clef-flash. One person writing about their own product: 0.49 and down on clef, 0.72 and down on clef-flash |
| The reader must see it at once, which holds a mail, from | 0.30 for both | Mail of those kinds scored 0.63 and up, mail that may move 0.54 and down. Set low on purpose, so a mail in doubt stays |
| The reader is asked personally, which holds a mail, from | 0.75 for both | Direct asks and pending invitations scored 0.85 and up, mail that may move 0.70 and down. A digest of missed chat activity that names one mention scored 0.56 to 0.66 and moves |

### What to know before trusting the numbers

1. **Expect a lower blind grade than these tables.** The gaps so far were 14 and then 5 points. Named causes are fixed in the setup, which has carried over each time. Causes nobody has named yet will not be.
2. **The customer call-off rule is the weakest fix.** clef-flash separates a call-off from a customer's request for a quote by only 0.10, on two fixtures. A wrong answer there swaps Kunder and Uppdrag, and never moves a mail.
3. **A separate yes/no question for assignments was tried and dropped.** It scored a call-off 0.97 and ordinary customer inquiries 0.82 to 0.93, so it could not tell them apart.
4. **Sales pitch against newsletter is still one choice,** and so is a broker's request against a customer's when the CRM knows neither.
5. **The calendar signal is not checked against real Gmail.** It reads `Content-Type`, `Content-Class` and `Sender`.
6. **Personal descriptions have only a small tuning set.** A description can add a label but cannot prove that mail may leave the inbox.
7. **"Must see it at once" is tuned on my own 43 mails.** Real codes and notices, in other languages or buried in longer text, may score lower. The next real preview should count `held: now` against the 19 known cases.
8. **Some movable mail sits near the "must see it at once" floor of 0.30.** An expiring share link and a voicemail on clef scored 0.26 to 0.34 across wording changes; voicemail is now named as may-move. Kinds like these can land on both sides of the hold on real mail. Raising the floor to about 0.5 would clear them, but would also move any real code or security notice that scores between 0.3 and 0.5, so I left it.
9. **"Asked personally" and "written for many" are tuned on my own mails, and "written for many" did not hold the real group mail.** It is true of a small project group; only the sent-mail fact held that. clef-flash keeps 0.08 between a personal product mail and its floor for "written for many". "Asked personally" has 0.15 between the lowest direct ask and the highest movable mail, with the floor nearer the movable side.

## Size, build and runtime

| | Rust, earlier measurement | TypeScript, before |
|---|---|---|
| Source lines | 1,457 in 10 files | 498 in 5 files |
| Test and tool lines | 1,337 | 631 |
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
