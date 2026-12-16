# ghostless project schema

A voice project is a directory with `manifest.json` whose `"kind"` is `"ghostless"`. `ghostless init` creates one. Commands walk upward from the working directory until they find that file, or you pass `--project`.

The voice directory is also a Git data repository. It is self-contained: no remote is required, and `build` works offline.

The development checkout contains [machine-readable JSON Schemas and contract fixtures](fixtures/contracts/README.md) for these files and the bridge protocol.

## Layout

```text
manifest.json           tracked    project settings
STYLE.md                tracked    optional. What a piece must do, contain, prove.
AUDIENCE.md             tracked    optional. Who reads the piece.
corpus/gold/            tracked    weight 3, prose. Your own unaided drafts.
corpus/silver/          tracked    weight 1, prose. Recent writing.
corpus/bronze/          tracked    weight 0.5, prose. Older writing.
corpus/spoken/          tracked    spoken layer. Default tier silver.
transcripts/            tracked    same as corpus/spoken.
gold/<date-slug>/       tracked    the edit library: before.md, after.md, meta.json
sessions/<session-id>/  tracked    an in-progress edit session (see below)
rules.json              tracked    writer decisions about mined voice rules
checks.json             tracked    writer decisions about yes/no edit checks
holdouts/               tracked    writing kept out of the build on purpose
voice-guide.md          ignored    written by build
voice-stats.json        ignored    written by build
voice-guide.paste.md    ignored    written by export
edits-summary.md        ignored
edits-summary.json      ignored
drafts/                 ignored    scratch AI drafts
stats/, exports/        ignored    suggested homes for extra output
raw/                    ignored    source recordings and video
```

| Path | Git | Read by build |
| --- | --- | --- |
| `manifest.json`, `corpus/`, `transcripts/` | tracked | yes |
| `STYLE.md`, `AUDIENCE.md` | tracked, optional | yes, folded into the guide, never measured |
| `gold/` (edit pairs) | tracked | yes, the `after` files, as gold or edited by provenance |
| `sessions/` (in-progress edits) | tracked | no |
| `rules.json` (voice-rule decisions) | tracked | yes, as confirmed rules |
| `checks.json` (yes/no edit checks) | tracked | yes, as confirmed checks |
| `holdouts/` | tracked | no |
| generated guides, stats, summaries, exports | ignored | `judge` and `export` read them when present |
| `drafts/`, `raw/`, temp files | ignored | no |

`init` writes the rules to `.gitignore` under `ghostless: voice-data repository`. They also ignore `*.paste.md`, `*.tmp`, `*.swp`, `*.swo`, `*~`, `*.bak`, `.DS_Store`, `Thumbs.db`, and raw media (`*.wav`, `*.mp3`, `*.m4a`, `*.aac`, `*.flac`, `*.ogg`, `*.opus`, `*.aiff`, `*.aif`, `*.caf`, `*.mp4`, `*.mov`, `*.mkv`, `*.webm`). A rebuild writes only ignored paths, so `git status` stays clean.

Tracked is not uploaded. A file is only sent somewhere when the writer adds a remote and pushes.

### Edit sessions

`sessions/<session-id>/` is a working edit record:

```text
sessions/<session-id>/
  session.json    id, createdAt, section, origin, sources, status, before/after files, baseline hash
  before.md       the immutable original (AI draft or earlier version)
  after.md        the recoverable working copy; the final once finished
  notes.md        optional writer notes on why the edit happened
  receipt.json    written by finish: provenance, hashes, learned path, measured shifts
```

```json
{
  "kind": "ghostless-edit-session",
  "version": 1,
  "id": "2026-01-02-notes",
  "date": "2026-01-02",
  "createdAt": "2026-01-02T13:00:00Z",
  "section": "notes",
  "origin": "ai-first",
  "sources": ["https://example.org/reference"],
  "sourceDraftName": "draft.md",
  "status": "open",
  "beforeFile": "before.md",
  "afterFile": "after.md",
  "notesFile": "notes.md",
  "receiptFile": "receipt.json",
  "beforeSha256": "…"
}
```

`ghostless start <draft>` creates the session and copies the draft into both `before.md` and `after.md`. `before.md` is immutable; `snapshot` and `finish` verify its SHA-256. `after.md` is the working copy: the Writing Studio autosaves it, and `finish` uses it as the final unless an explicit `final` path is passed. `finish` learns the pair into `gold/` through `learn`, so the session and its learned pair share a name and a diff.

`origin` is `ai-first` or `writer-first` (the same values as `learn`), and it is only a claim about the first draft. It does not by itself decide whether the final is gold; see [Provenance](#provenance). `sources` are portable references the writer supplies; source files are never copied. `status` is `open` while the writer is still editing and `final` after finish.

`<session-id>` is `YYYY-MM-DD[-<section>][-N]`:

- the UTC date,
- the section, lowercased with non-alphanumeric runs collapsed to `-` and trimmed (omitted when there is no section),
- `-2`, `-3`, … only when that id already exists under `sessions/`.

`learn` uses the same slug for `gold/`. Ids are never reused; `start` asks `ghostless.project.new_session_id(root, date=..., section=...)` for an unused one. `build` ignores `sessions/` entirely. The session is not evidence until the writer finishes it, at which point `finish` learns the pair into `gold/`. A session in `sessions/` is tracked, so committing it commits the AI draft too; leave scratch drafts in ignored `drafts/` instead.

Finishing is idempotent: `finish` with the same final returns the same receipt and never learns the pair twice. Changing the final after finish requires a new session. `ghostless sessions --project DIR` lists sessions; `ghostless learn --before --after` remains available for pairs outside a session.

`holdouts/` is tracked and never read by `build` or `judge`. Use it for writing you want to keep out of the measurement while testing whether the guide generalizes.

## Voice-data repository

`ghostless init` creates the directories, writes `.gitignore`, and runs `git init` in the voice directory. That is local history only: it does not add a remote, stage files, commit, or push. `init --no-git` skips the repository and still writes the rules. A directory that is already inside a larger Git repository gets the rules but no nested repository.

Migrate a v0.1 project with:

```bash
ghostless migrate --project ~/voice
```

v0.1 wrote a block that ignored `corpus/`, `transcripts/`, and `gold/`. `migrate`:

1. detects that exact block and removes it (and fails closed if the block was edited by hand),
2. appends the voice-data rules once, preserving rules the writer added,
3. creates missing directories and `.gitkeep` files,
4. creates local Git history unless `--no-git`,
5. stages and commits nothing.

It prints the path-scoped `git add` to run after reviewing `git status`. On a directory whose writing was kept out of Git before, prefer that explicit path list over `git add -A`.

`migrate` also reports how existing pairs land: writer-first pairs stay gold, and AI-first pairs are measured as edited until you promote them. No `meta.json` is rewritten; the default is applied on read. See [Provenance](#provenance).

A private remote is optional and always explicit:

```bash
cd ~/voice
git add -- manifest.json .gitignore corpus transcripts gold sessions holdouts
git commit -m "Start voice-data history"
git remote add origin <private-repo-url>
git push -u origin HEAD
```

Pushing sends the tracked writing and edit pairs to that host. ghostless never creates a remote, pushes, or fetches; `init`, `migrate`, `build`, `judge`, `learn`, and `export` are local. The only network call in the CLI is the optional release check, which sends no writing.

Text files are `.md`, `.markdown`, and `.txt`. `README.md` is skipped. A subfolder of a tier becomes the section (`corpus/gold/notes/desk.md` → section `notes`) unless frontmatter sets `section`.

## manifest.json

```json
{
  "kind": "ghostless",
  "version": 1,
  "weights": { "gold": 3, "silver": 1, "bronze": 0.5, "edited": 0.5 },
  "goldVoiceMinimum": 10,
  "updateCheck": true,
  "failUnder": 70,
  "pieces": []
}
```

| Field | Meaning |
| --- | --- |
| `weights` | Positive multipliers for `gold`, `silver`, `bronze`, and `edited`. Defaults above. |
| `goldVoiceMinimum` | Once this many gold written pieces exist, bronze is format-only. Spoken gold and edited AI-first finals do not count. |
| `updateCheck` | `false` turns off the daily release check when you run from this project. |
| `rules` | Optional `{"minimumSupport": N}`. Distinct pieces a cut/add word must recur in before it becomes a rule candidate. Default 3. |
| `failUnder` | `judge` exits 1 below this score, and when there is no usable voice data to compare against. Banned tells and structural tells lower the score and set `reviewRequired`, but do not fail on their own. |
| `overrides` | Optional `{metric: number}` pins that replace a measured target in `judge`, `eval`, and the voice guide. Use it when the corpus encodes a habit the writer wants gone: `{"emDashesPer1k": 0}` makes any em dash warn, instead of the measured ~8. Keys are the six two-direction metrics plus `emDashesPer1k`; values are zero or more (`openerShare` at most 1). `build` writes the pinned value as the Weighted target and keeps the measured value in the Unweighted column, with an explicit override note in the guide. |
| `placeholder` | Optional plain name (e.g. `"FRANK"`) used for unfilled gaps. `judge` flags any `[UPPERCASE_NAME: ...]` bracket for review, and also matches this token case-insensitively, so `[frank: ...]` flags too. `build` writes the token into the voice guide's Rules, and the draft skill uses it. Default: `"WRITER"`. |
| `pieces` | Optional explicit `{path, tier, section, kind}` rows. They override discovery. |

`gold`, `silver`, and `bronze` hold writing the writer stands behind. `edited` holds AI-first finals: model prose the writer revised but has not promoted. An old manifest without an `edited` weight gets the default of 0.5.

Frontmatter on a source file is a simple `key: value` block:

```markdown
---
section: notes
tier: gold
kind: spoken
---
```

`kind: spoken` on a file in `corpus/gold` keeps gold's weight but only the spoken metrics. `tier: gold` on a file in `corpus/spoken` does the same. Use that for an unaided dictation you want at gold weight.

## Pools

| Pool | Metrics | Spoken | Bronze after the gold threshold | Edited AI-first finals |
| --- | --- | --- | --- | --- |
| rhythm | median sentence length, sentence-length mix, contractions per 1k, I per 1k, And/But/So openers | counts, at its tier weight | excluded | excluded |
| diction | em dashes per 1k, questions per 1k, signature phrases, ban list | excluded | excluded | excluded |
| format | median paragraph length | excluded | counts | counts, capped (see below) |

An `edited` piece is the `after` file of a learned AI-first pair that the writer has not promoted. Its words are mostly the model's, so it never sets rhythm, signature phrases, or the ban list. It informs paragraph length only, and the whole edited pool is capped at 25% of the weight of the writer-authored prose (`gold` + `silver` + `bronze`). One unevidenced AI draft cannot outvote the corpus, and neither can fifty. The writer's *changes* still count as edit evidence: the diff stays in `meta.json`, `edits-summary.json`, and the guide's "what your edits do" section regardless of tier. A section that holds only edited finals is not offered as a section target; `judge --section` on it fails the same way an unknown section does.

Sentence mix: short is 1–10 words, medium 11–20, long 21+. The median is the smallest value whose cumulative weight reaches half the weight in that pool.

Signature phrases are 2- and 3-word sequences that appear at least twice in the diction pool, not made of function words.

The absent-tell list is the catalog in `ghostless.tells.AI_TELLS` minus any tell that appears in the diction pool. A written sample under 1,500 words makes the list provisional; review each hit in context. Spoken lines never remove a tell from the ban list. Tells that do appear are listed as in use so they are not banned.

`build` writes weighted targets and the same pools at weight 1 (unweighted), plus a per-tier breakdown. The per-tier bronze numbers still include bronze voice, so you can see what the threshold dropped. `judge` uses the weighted targets. `--section` swaps in that section's weighted targets. The ban list stays global.

`voice-stats.json` also carries `goldPieces`, an `edited` block (pieces, configured weight, counted weight, cap share), a `provenance` count by origin, per-file `origin`, `confirmation`, `model`, and `tool` in `files[]`, and a derived `rules` snapshot (see [Voice rules](#voice-rules)).

### Corpus cleanup

Measurement reads prose, not formatting. Every measure (`words`, `paragraphs`, `count_em_dashes`, `split_sentences`, `measure`) runs `text.strip_non_prose` first, which:

- removes YAML frontmatter, HTML comments, and fenced code (including tilde fences and an unclosed final fence),
- removes inline code, images (including alt text), footnote references, and link reference definitions,
- unwraps Markdown links (inline and reference) to their text and drops the URL,
- removes autolinks, bare URLs, HTML tags, ATX heading lines, blockquote markers, list markers, task boxes, horizontal rules, and table rules; table pipes become spaces.

Link text is kept because the writer wrote it. Emphasis markers are kept so `learn` still reports an emphasis-only revision as a structural change. For text with none of this syntax the result is exactly `normalize(text)`, so existing prose measurements do not move.

## Editorial notes: STYLE.md and AUDIENCE.md

Voice is measured; substance is not. Two optional, tracked files let a writer
state what the counts never claim to check, and `build` folds both into the
guide (and the paste export) without measuring them.

| File | Holds |
| --- | --- |
| `STYLE.md` | What a piece must do, contain, and prove: argument, evidence, structure, publication readiness. |
| `AUDIENCE.md` | Who reads it: situation, prior knowledge, wants, interests, resistance. |

The boundary is deliberate. Wording and rhythm are measured in the Targets
table, and recurring cut/add words become voice rules under `ghostless rules`
(see [Voice rules](#voice-rules)); neither belongs in `STYLE.md`. `STYLE.md` and
`AUDIENCE.md` carry substance and reader context, which no number claims to
check. Absence never blocks a build; the guide marks each missing file with a
one-line pointer.

`ghostless save --style "..."` appends a dated line to `STYLE.md`;
`ghostless save --audience "..."` does the same for `AUDIENCE.md`. Saving the
same rule on the same day is a no-op. Both files are tracked like the corpus,
so they are committed, never uploaded. `build` re-reads them, so edit either
file and rebuild to refresh the guide.

## Provenance

Provenance is recorded, never measured. It answers two separate questions:

| Field | Values | Meaning |
| --- | --- | --- |
| `origin` | `unaided`, `writer-first`, `ai-first` | Where the first draft came from. |
| `confirmation` | `none`, `origin`, `promoted` | What the writer says about the final. |
| `model` | free text or `null` | The model that wrote the first draft, when known. |
| `tool` | free text or `null` | The harness or app that produced it, when known. |

Corpus files are `unaided` and confirmed by their origin, because they are the writer's own files. A learned pair carries whatever its `meta.json` says. Placement follows from provenance:

| Origin | Confirmation | Tier |
| --- | --- | --- |
| `unaided` | `origin` | `gold` (the tier comes from the folder) |
| `writer-first` | `origin` or `promoted` | `gold` |
| `ai-first` | `none` | `edited` |
| `ai-first` | `promoted` | `gold` |
| unknown (no `origin`) | `none` | `edited` |

Promotion is explicit:

```bash
ghostless learn --before a.md --after b.md --promote
ghostless promote 2026-01-02-notes
ghostless promote 2026-01-02-notes --demote
```

`promote` prints the edit rate, a warning when the final is still mostly model prose (below a 0.25 edit rate), the gold prose count before and after, and whether bronze just became format-only. Demoting returns the pair to `edited` and keeps the receipt. A `writer-first` pair is gold through its origin; demote only applies to AI-first finals.

### v0.1 pairs

v0.1 wrote `origin` and nothing else. There is no rewrite step: `build` applies this default on read.

| v0.1 `meta.json` | Placement |
| --- | --- |
| `origin: writer-first` | `gold` (confirmation is treated as `origin`) |
| `origin: ai-first` | `edited` (confirmation is treated as `none`) |
| no `origin` | `edited`, and `build` warns that the pair has no recorded origin |

The old pair still supplies edit evidence either way. Run `ghostless promote <slug>` to lift a specific AI-first final into gold; `ghostless learn --promote` does the same for a new pair.


## judge report and confidence

`judge_text` returns the score plus a `confidence` block describing the sample behind the targets, and a top-level `lowConfidence` boolean:

```json
{
  "score": 75,
  "confidence": {
    "level": "low",
    "trustworthy": false,
    "pieces": 5,
    "words": 167,
    "writtenWords": 145,
    "sentences": 14,
    "minimums": { "words": 1500, "pieces": 3 },
    "note": "Small sample: 167 measured words in 5 piece(s). ..."
  },
  "lowConfidence": true
}
```

Counts come from the unweighted block, so they describe the real sample rather than the weighted target. `words` is everything measured for rhythm (written prose plus spoken lines); `writtenWords` is the prose pool that sets diction and the ban list. `--section` reports that section's pieces and metrics. Levels:

| Level | Condition | Meaning |
| --- | --- | --- |
| low | no written prose, or fewer than 1,500 measured words, or fewer than 3 pieces | score is a smoke test, not a verdict |
| medium | under 5,000 words or under 10 pieces | usable, but noisy |
| high | 5,000+ words and 10+ pieces | sample supports the score |

`voice-guide.md` carries the same numbers under `## Sample size`, and the human-readable judge report prints a `corpus:` line and a `confidence:` line.

`ghostless judge --json` also includes `"stale"` (`true` or `false`) and `"staleSources"` (a sorted list of relative paths) comparing `voice-stats.json`'s modification time against `manifest.json`, `rules.json`, `checks.json`, `STYLE.md`, `AUDIENCE.md`, and files under `corpus/`, `transcripts/`, and `gold/`. When inputs are newer than `voice-stats.json`, `judge` and `export` print a one-line notice on `stderr` advising `ghostless build`, keeping `stdout` clean and never rewriting `voice-stats.json` or `voice-guide.md` on read.

## Held-out evaluation

`ghostless eval` (module `ghostless.eval`) tests whether the score predicts acceptance rather than adding metrics.

1. Read every `gold/<slug>/` pair and recompute its edit rate from `before.md` and `after.md` with `ghostless.learn.diff_texts` (#10). `meta.json` is not trusted for this, so old pairs stay on the current definition.
2. Choose the holdout strategy:
   - **Leave-one-out CV (`--cv`)**: automatic when there are 3–30 edit pairs and `--holdout` is omitted, or forced with `--cv`. Each fold removes one pair's `after.md`, compiles targets from the remaining corpus, and judges that pair's `before.md` out of sample (`"cv": true`).
   - **Single seeded split (`--holdout`)**: split pairs into train and holdout with a seeded shuffle (`--seed`, default 0; `--holdout`, default about a third, at least one; `"cv": false`). Build targets with all held-out pairs' `after.md` pieces removed. `--cv` and `--holdout` cannot be combined.
3. Judge each held-out `before` draft against its fold/train targets, then compare scores with the pairs' edit rates. A pair with an edit rate at or below 0.15 counts as accepted.
4. Report Pearson and Spearman correlation (Spearman is the direction used, because it is rank-based), the mean score for accepted vs revised drafts, and the item-level rows. A score that predicts acceptance correlates negatively with edit rate. `holdout.passRate` is computed over judged (scored) items only (`null` when `judged` is 0).

Prose files placed in `holdouts/` (`.md`, `.markdown`, `.txt`; skipping dotfiles, `README.md`, `.gitkeep`, and empty bodies; section from frontmatter `section` or subfolder) are never read by `build`. Whenever both `holdouts/` and corpus pieces exist, `eval` scores `holdouts/` against the full corpus targets with zero leakage and attaches a `"holdouts"` block (`pieces`, `train`, `summary`, `items`).

With no learned pairs:
- If `holdouts/` has prose and the corpus has fewer than two gold prose pieces, `eval` runs `"mode": "holdouts"` against the corpus targets instead of failing.
- Otherwise `eval` holds out gold prose pieces (`"mode": "prose"`), judges them, and reports mean score and pass rate (attaching `"holdouts"` if present). That is only a generalization check: `acceptance` is `null` and no correlation is claimed.

```json
{
  "ok": true,
  "mode": "edits",
  "cv": false,
  "seed": 0,
  "totalCount": 4,
  "holdoutCount": 3,
  "train": { "pieces": 1, "words": 24, "sentences": 4, "confidence": "low" },
  "holdout": { "pieces": 3, "judged": 3, "meanScore": 72.67, "meanEditRate": 0.3, "passRate": 0.67 },
  "correlation": { "pearson": -1.0, "spearman": -1.0, "n": 3 },
  "acceptance": {
    "threshold": 0.15,
    "accepted": { "count": 2, "meanScore": 100.0 },
    "revised": { "count": 1, "meanScore": 18.0 },
    "scoreGap": 82.0
  },
  "direction": "negative",
  "verdict": "Higher scores came with lighter edits (r=-1.00, n=3).",
  "items": [],
  "holdouts": null
}
```

Correlations need at least three judged pairs; below that the fields are `null` and the verdict says so. `eval` exits 1 when there is not enough corpus to hold anything out.

## learn meta.json

```json
{
  "date": "2026-01-02",
  "section": "notes",
  "origin": "ai-first",
  "provenance": {
    "origin": "ai-first",
    "confirmation": "none",
    "model": "claude-sonnet-4-5",
    "tool": "cursor"
  },
  "kind": "prose",
  "beforeFile": "before.md",
  "afterFile": "after.md"
}
```

`provenance` is canonical. The top-level `origin` is a v0.1 mirror kept in sync for older readers. `origin` is `ai-first` (an AI draft the writer edited) or `writer-first` (the writer drafted first); `model` and `tool` are optional and there is no fixed vocabulary. An AI-first final is measured as `edited` unless its `provenance.confirmation` is `promoted`; a writer-first final is gold. Identical before/after pairs cannot be learned twice.

`meta.json` also carries an edit receipt:

| Field | Meaning |
| --- | --- |
| `deletions`, `insertions`, `replacements` | Sequence-aware token counts. A replacement counts once; moved tokens are taken out of deletions and insertions. |
| `movedTokens`, `movedSpans` | Tokens that appear on both the deleted and inserted side, grouped into contiguous before-side spans. A pure reorder is nonzero here and zero in deletions/insertions. |
| `tokenEdits` | `deletions + insertions + replacements + movedTokens`. |
| `unchangedTokens` | Tokens the alignment left in place. |
| `editRate`, `editRateDenominator` | `tokenEdits / (tokenEdits + unchangedTokens)`: the share of aligned token positions that were edited. `0` means the token sequence did not change; `1` means nothing survived in place. Reorders count because moved tokens are edits. The rate stays in `[0, 1]` and is comparable across drafts and sessions. Structural changes are reported separately because punctuation marks and word tokens are different units. |
| `structuralChanges` | Punctuation deltas by mark (plus punctuation reordering when the counts match but positions moved), paragraph-count changes, and moved paragraphs. This keeps a punctuation-only or paragraph-only edit visible even when every word is unchanged. |
| `paragraphsBefore`, `paragraphsAfter`, `sentencesBefore`, `sentencesAfter` | Structural counts for the same receipt. |

`removedWords` and `addedWords` stay bag-of-words vocabulary lists for the repeated cut/add rollups. `wordsRemoved` and `wordsAdded` are sequence-aware: each is deletions or insertions plus replacements. `edits-summary.json` rolls up those counts, the sentence-length shift, the contraction shift, the edit rate, moves, structure, and words cut or added in more than one distinct edit pair.

## Voice rules

`build` mines `edits-summary.json` for words and structural habits the writer cuts, adds, or restructures across distinct finished pieces. A pattern is a *candidate* only after it recurs in `rules.minimumSupport` distinct pieces (default 3). One or two edits are never enough. Even a qualifying candidate is only a hypothesis until the writer confirms it.

Eight candidate rule patterns exist:

| Id | Meaning |
| --- | --- |
| `cut:<word>` | the writer removes `<word>` |
| `add:<word>` | the writer adds `<word>` |
| `struct:cut-em-dash` | net negative delta on em dashes (`—`) |
| `struct:add-em-dash` | net positive delta on em dashes (`—`) |
| `struct:cut-semicolon` | net negative delta on semicolons (`;`) |
| `struct:cut-exclamation` | net negative delta on exclamation marks (`!`) |
| `struct:split-paragraphs` | net positive delta on paragraph count |
| `struct:merge-paragraphs` | net negative delta on paragraph count |

Each candidate carries `support` (distinct pieces), `pieces`, `sections`, `origins`, up to three `examples` (`{slug, receipt, before_snippet, after_snippet}`), and up to three `counterexamples` (`{slug, receipt, snippet}`: for `cut:`/`add:`, pieces that had the word on the relevant side but did not make the edit; for `struct:`, pieces that moved the same structural feature in the opposite direction). `receipt` points at `sessions/<id>/receipt.json` when a finished session produced the pair, otherwise at `gold/<slug>`.

`rules.json` at the project root is tracked and is the single source of truth for decisions. `build` reads it; only `ghostless rules` writes it.

```json
{
  "kind": "ghostless-rules",
  "version": 1,
  "confirmed": {
    "cut:delve": {
      "at": "2026-11-11T09:00:00Z",
      "receipts": ["sessions/2026-01-02-notes/receipt.json", "gold/2026-01-04-notes"],
      "pieces": ["2026-01-02-notes", "2026-01-04-notes", "2026-01-06-notes"]
    }
  },
  "rejected": {
    "add:honestly": { "at": "2026-11-11T09:05:00Z" }
  },
  "retired": {
    "cut:very": { "at": "2026-11-11T09:10:00Z" }
  },
  "scope": {
    "cut:delve": "notes"
  }
}
```

Status resolution, in order:

1. a `rejected` or `retired` decision wins and is never reintroduced by a rebuild;
2. then `confirmed`;
3. otherwise the candidate is a `hypothesis` once it has enough support.

```bash
ghostless rules                                  # confirmed, hypotheses, suppressed
ghostless rules confirm cut:delve --section notes
ghostless rules reject add:honestly
ghostless rules retire cut:very
ghostless build
```

`confirm` records the receipt references the decision rests on. `--section` scopes a confirmed rule. `build` writes the derived snapshot to `voice-stats.json` under `rules` and renders `## Voice rules` in `voice-guide.md`, keeping confirmed rules, hypotheses, and the measured targets visibly separate.

## Edit checks

A check is one yes/no sentence the writer saves from an edit, for a judgment `judge` does not score. The sentence is theirs. `learn --check` and `finish --check` store it on the pair. `ghostless checks add <slug> --text` does the same for a pair that is already learned. It is inactive until `ghostless checks confirm`. `reject` records the decision in `checks.json`. A later edit that repeats the sentence does not create a new hypothesis. An explicit `confirm` can reverse a rejection, which is the same gate as a voice rule.

The gradable witness is a short span the edit added or cut. The writer quotes it in double quotes. If they do not, and the edit has exactly one such span, that span is the witness. A span `judge` already scores (a catalog tell, or a check that restates sentence length, contractions, em dashes, and the other mechanical metrics) is refused. Polarity comes from the edit: a span cut from the before must be absent, and a span added in the after must be present. The after file therefore passes at the time you save the check. Grading uses that same exact span. It does not paraphrase, and it does not call a model. Straight and curly quotes are the same sentence and the same span. A line break or a run of spaces between the span's words still matches, and an apostrophe stays part of the word. A markdown heading's text counts.

```json
{
  "kind": "ghostless-checks",
  "version": 1,
  "confirmed": {
    "check:the-opener-does-not-copy-level-9-ab12cd": {
      "at": "2026-11-16T09:00:00Z",
      "text": "The opener does not copy \"Level 9:\".",
      "span": "Level 9:",
      "polarity": "forbid",
      "pair": "2026-01-02-notes",
      "section": "notes"
    }
  },
  "rejected": {}
}
```

`section` limits the check to held-out befores in that section. Null means every section. The after file of `pair` is always graded, as the case that already passes.

`ghostless eval` reports `confirmedChecks.label` as passes over checks, for example `12/14`. The denominator is each confirmed check applied to each in-scope held-out before, plus that check's after. The mechanical score, correlation, and verdict are unchanged. A grade session is written under ignored `stats/check-grades/<id>.json`. The id changes when the drafting skill (`skills/ghostless-draft/SKILL.md`), `voice-guide.md`, the confirmed set, or the holdout changes. Unchanged inputs keep the id and are graded again from the files.

The session fingerprint includes each held-out before's contents and section, plus each check's after contents. The grade file records these hashes in `holdoutCases` and `afterSha256`, so editing a case keeps its previous grade session intact. `skillFiles` records hashes of the packaged drafting skill and installed copies in the supported harness directories. Since eval cannot identify the calling harness, changing any installed copy starts a new session. For a custom installation parent, set `GHOSTLESS_SKILLS_DIR` when running eval as well as when installing. `skillSha256` summarizes those skill files (or is the file hash when there is only one).

`build` copies the summary into `voice-stats.json` under `checks` and renders `## Confirmed checks` in the guide. It reads `checks.json` and does not write it.

## Suite data

`~/.ghostless/` (or `GHOSTLESS_HOME`) holds the installer state: `suite-root` for persistent installs, `version`, `config.json`, `last-update-check`, `logs/`. It is not the corpus. A one-off npx/pnpm run copies skills and does not replace `suite-root` with its temporary cache path. `config.json` `{"updateCheck": false}` disables the release check on this machine. `GHOSTLESS_NO_UPDATE=1` and `GHOSTLESS_UPDATE_CHECK=0` do the same.

### Default project

When the voice data lives somewhere other than the working directory, `ghostless use` remembers it:

```bash
ghostless use ~/voice
# Default project: /Users/frank/voice
```

That writes `defaultProject` into `~/.ghostless/config.json`, keeping every other key in the file. Project resolution, in order:

1. `--project` on the command line,
2. `GHOSTLESS_PROJECT`,
3. a `manifest.json` found by walking up from the working directory (including a `voice/` subfolder),
4. `defaultProject` from the home config.

`ghostless locate` and `ghostless doctor` print which source won, e.g. `Project: /Users/frank/voice (via defaultProject)`. A `defaultProject` that no longer points at a ghostless project fails loudly and names the fix (`ghostless use` at the right directory) instead of silently falling through.

Skill links, from `crates/cli/src/harness.rs`:

| Harness | Skills directory |
| --- | --- |
| claude-code | `~/.claude/skills` |
| cursor | `~/.cursor/skills` |
| codex | `~/.codex/skills` |
| opencode | `~/.config/opencode/skills` |
| pi | `~/.pi/agent/skills` |
| gemini-cli | `~/.gemini/skills` |
| hermes-agent | `~/.hermes/skills` |
| muse, agents | `~/.agents/skills` |

Detection is the harness home directory, plus a `muse` binary for Muse. `auto` falls back to Claude Code when nothing is detected.

## ghostless bridge

`ghostless bridge` reads one UTF-8 JSON object per line and writes one UTF-8 JSON object per line. `NaN` and `Infinity` are rejected. A request is `{"id","method","params"}`. A success is `{"id","ok":true,"result"}`. A failure is `{"id","ok":false,"error"}` and echoes `id` when the line parsed. Types live in `crates/core/src/schema.rs`; dispatch lives in `crates/cli/src/bridge.rs`.

The long-lived worker caches `voice-stats.json` by mtime for `judge_text`. A one-shot `handle_request` does not keep that cache. `build` drops the cache and rebuilds. `ProjectError`, `OSError`, and `ValueError` become `ok: false`. A missing stats file is still `ok: true` with `needsBuild: true`.

```text
ping
resolve_project
judge_text
sessions_list
session_start
session_snapshot
session_finish
build
rules_list
rules_decide
checks_list
checks_decide
save_note
promote
```

| Method | Params | Result |
| --- | --- | --- |
| `ping` | none | `{version}` |
| `resolve_project` | optional `path` | `{project, source}`, either null |
| `judge_text` | `project`, `text`, optional `section` | judge report plus `stale`, `staleSources`, `availableSections`, `confirmedChecks`; or `{needsBuild, error}` |
| `sessions_list` | `project` | session rows, plus `section`, `origin`, and receipt `editRate` / `learnedPath` when readable |
| `session_start` | `project`, `draft`, optional `section`, `origin` (default `ai-first`), `sources` | session metadata plus `path` |
| `session_snapshot` | `project`, `session`, `after`, `notes` | `{id, path, savedAt}` |
| `session_finish` | `project`, `session`, optional `final`, `note`, `checks`, `promote`, `rebuild` | receipt; `promote` and `rebuild` add `promotion` and `rebuilt` on success, or messages in `warnings` if either follow-up fails |
| `build` | `project` | `{goldPieces, counts, bronzeFormatOnly, warnings, generatedAt}` |
| `rules_list` | `project` | confirmed, hypotheses, rejected, retired |
| `rules_decide` | `project`, `action` (`confirm`, `reject`, `retire`), `ruleId`; `confirm` takes `section` or `global` | decision record |
| `checks_list` | `project` | confirmed, pending, rejected |
| `checks_decide` | `project`, `action` (`confirm`, `reject`, `add`), `target`; `confirm` takes `section` or `global`; `add` takes `text` | decision record, or the written pair check |
| `save_note` | `project`, `kind`, `text` | `{path, created, appended}` with `path` as a string |
| `promote` | `project`, `slug`, optional `demote` | promotion result; `demote` sends it to edited instead of gold |

`global` is a boolean and applies only to `confirm`. It cannot be combined with `section`. On `rules_decide`, `global` confirms the rule with no section. On `checks_decide`, `global` clears a previous section. `section` and `global` on `reject`, `retire`, or `add` are errors. `receipt.json` still wins: snapshot and finish refuse a session that already has one, and finish checks `beforeSha256` before it writes.
