//! Weighted voice statistics and corpus confidence thresholds.
//! Mirrors `lib/ghostless/stats.py`.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::io::round_half_to_even;
use crate::schema::{
    CompiledStats, ConfidenceLevel, ConfidenceMinimums, CorpusConfidence, Distribution,
    EditSummary, EditedPoolInfo, FileRow, Kind, MetricBlock, Metrics, OVERRIDABLE_METRICS,
    OpenerRates, PieceCounts, Pool, ProvenanceCounts, PyNumber, SectionBlock, SignaturePhrase,
    Tier, TierCounts,
};
use crate::tells::split_catalog;
use crate::text::{STOPWORDS, is_contraction, measure, strip_non_prose};

pub const SHORT_MAX: usize = 10;
pub const MEDIUM_MAX: usize = 20;
pub const PHRASE_LIMIT: usize = 12;

/// The edited pool can never carry more than this share of the writer-authored
/// prose weight.
pub const EDITED_MAX_SHARE: f64 = 0.25;

pub const CONFIDENCE_MIN_WORDS: usize = 1500;
pub const CONFIDENCE_MIN_PIECES: usize = 3;
pub const CONFIDENCE_HIGH_WORDS: usize = 5000;
pub const CONFIDENCE_HIGH_PIECES: usize = 10;

/// Default tier weights matching `DEFAULT_WEIGHTS` in `lib/ghostless/stats.py`.
pub fn default_weights() -> IndexMap<Tier, f64> {
    let mut map = IndexMap::with_capacity(4);
    map.insert(Tier::Gold, 3.0);
    map.insert(Tier::Silver, 1.0);
    map.insert(Tier::Bronze, 0.5);
    map.insert(Tier::Edited, 0.5);
    map
}

#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub path: String,
    pub tier: Tier,
    pub kind: Kind,
    pub section: Option<String>,
    pub weight: f64,
    pub text: String,
    pub origin: Option<String>,
    pub learned: bool,
    pub confirmation: Option<String>,
    pub model: Option<String>,
    pub tool: Option<String>,
}

impl Piece {
    pub fn simple(
        path: impl Into<String>,
        tier: Tier,
        kind: Kind,
        section: Option<String>,
        weight: f64,
        text: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            tier,
            kind,
            section,
            weight,
            text: text.into(),
            origin: None,
            learned: false,
            confirmation: None,
            model: None,
            tool: None,
        }
    }
}

/// Return `value` as a JSON object map if it is an object, else `None`.
pub fn as_mapping(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value.and_then(Value::as_object)
}

/// Return the `metrics` sub-object from a metric block if present.
pub fn metrics_of(block: Option<&Map<String, Value>>) -> Option<&Map<String, Value>> {
    block
        .and_then(|m| m.get("metrics"))
        .and_then(Value::as_object)
}

/// Return `targets` with manifest override values pinned on top.
pub fn apply_overrides(
    targets: &Map<String, Value>,
    overrides: Option<&Map<String, Value>>,
) -> Map<String, Value> {
    let mut pinned = targets.clone();
    let Some(overrides) = overrides else {
        return pinned;
    };
    for (key, value) in overrides {
        if OVERRIDABLE_METRICS.contains(&key.as_str()) && value.is_number() {
            pinned.insert(key.clone(), value.clone());
        }
    }
    pinned
}

/// Return `targets` with typed `IndexMap<String, f64>` overrides pinned on top.
pub fn apply_float_overrides(
    targets: &Map<String, Value>,
    overrides: Option<&IndexMap<String, f64>>,
) -> Map<String, Value> {
    let mut pinned = targets.clone();
    let Some(overrides) = overrides else {
        return pinned;
    };
    for (key, &value) in overrides {
        if OVERRIDABLE_METRICS.contains(&key.as_str())
            && let Some(num) = serde_json::Number::from_f64(value)
        {
            pinned.insert(key.clone(), Value::Number(num));
        }
    }
    pinned
}

/// Return the pools a piece is allowed to contribute to.
pub fn pools_for(piece: &Piece, bronze_format_only: bool) -> HashSet<Pool> {
    let mut set = HashSet::new();
    match piece.kind {
        Kind::Spoken => {
            if piece.tier != Tier::Edited {
                set.insert(Pool::Rhythm);
            }
        }
        Kind::Prose => match piece.tier {
            Tier::Bronze if bronze_format_only => {
                set.insert(Pool::Format);
            }
            Tier::Edited => {
                set.insert(Pool::Format);
            }
            Tier::Gold | Tier::Silver | Tier::Bronze => {
                set.insert(Pool::Rhythm);
                set.insert(Pool::Diction);
                set.insert(Pool::Format);
            }
        },
    }
    set
}

/// Smallest value at which the cumulative weight reaches half the total.
pub fn weighted_median(observations: &[(f64, f64)]) -> Option<f64> {
    let mut items: Vec<(f64, f64)> = observations
        .iter()
        .copied()
        .filter(|&(_, w)| w > 0.0)
        .collect();
    if items.is_empty() {
        return None;
    }
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = items.iter().map(|&(_, w)| w).sum();
    let half = total / 2.0;
    let mut covered = 0.0;
    for (value, weight) in &items {
        covered += *weight;
        if covered >= half {
            return Some(*value);
        }
    }
    items.last().map(|&(v, _)| v)
}

fn per_1k(count: f64, words: f64) -> Option<f64> {
    if words <= 0.0 {
        return None;
    }
    Some(round_half_to_even(1000.0 * count / words, 4))
}

fn distribution(observations: &[(f64, f64)]) -> Distribution {
    let total: f64 = observations
        .iter()
        .filter(|&&(_, w)| w > 0.0)
        .map(|&(_, w)| w)
        .sum();
    if total <= 0.0 {
        return Distribution {
            short: None,
            medium: None,
            long: None,
        };
    }
    let mut short = 0.0;
    let mut medium = 0.0;
    let mut long = 0.0;
    for &(length, weight) in observations {
        if weight <= 0.0 {
            continue;
        }
        if length <= SHORT_MAX as f64 {
            short += weight;
        } else if length <= MEDIUM_MAX as f64 {
            medium += weight;
        } else {
            long += weight;
        }
    }
    Distribution {
        short: Some(round_half_to_even(short / total, 4)),
        medium: Some(round_half_to_even(medium / total, 4)),
        long: Some(round_half_to_even(long / total, 4)),
    }
}

fn keep_gram(gram: &[String]) -> bool {
    if gram.is_empty() {
        return false;
    }
    if STOPWORDS.contains(&gram[0].as_str()) || STOPWORDS.contains(&gram[gram.len() - 1].as_str()) {
        return false;
    }
    if gram.iter().all(|t| STOPWORDS.contains(&t.as_str())) {
        return false;
    }
    gram.iter().all(|token| {
        let is_alpha = !token.is_empty() && token.chars().all(char::is_alphabetic);
        (is_alpha && token.chars().count() >= 3) || token == "i" || is_contraction(token)
    })
}

fn signature_phrases(sentences: &[(usize, f64, Vec<String>)]) -> Vec<SignaturePhrase> {
    let mut weighted: HashMap<String, f64> = HashMap::new();
    let mut raw: HashMap<String, usize> = HashMap::new();
    let mut pieces_seen: HashMap<String, HashSet<usize>> = HashMap::new();
    let total_pieces: usize = sentences
        .iter()
        .filter(|(_, w, _)| *w > 0.0)
        .map(|(idx, _, _)| *idx)
        .collect::<HashSet<_>>()
        .len();

    for (piece_index, weight, tokens) in sentences {
        if *weight <= 0.0 {
            continue;
        }
        for size in [2usize, 3usize] {
            if tokens.len() < size {
                continue;
            }
            for index in 0..=(tokens.len() - size) {
                let gram = &tokens[index..index + size];
                if !keep_gram(gram) {
                    continue;
                }
                let phrase = gram.join(" ");
                *weighted.entry(phrase.clone()).or_insert(0.0) += *weight;
                *raw.entry(phrase.clone()).or_insert(0) += 1;
                pieces_seen.entry(phrase).or_default().insert(*piece_index);
            }
        }
    }

    let mut ranked: Vec<String> = if total_pieces >= 2 {
        pieces_seen
            .iter()
            .filter(|(_, seen)| seen.len() >= 2)
            .map(|(p, _)| p.clone())
            .collect()
    } else {
        raw.iter()
            .filter(|(_, count)| **count >= 2)
            .map(|(p, _)| p.clone())
            .collect()
    };

    ranked.sort_by(|a, b| {
        weighted[b]
            .total_cmp(&weighted[a])
            .then_with(|| raw[b].cmp(&raw[a]))
            .then_with(|| a.cmp(b))
    });

    ranked
        .into_iter()
        .take(PHRASE_LIMIT)
        .map(|phrase| SignaturePhrase {
            count: raw[&phrase],
            weight: round_half_to_even(weighted[&phrase], 4),
            phrase,
        })
        .collect()
}

fn round_median(value: Option<f64>) -> Option<PyNumber> {
    value.map(PyNumber::clean)
}

/// Summarize a slice of pieces across rhythm, diction, and format pools.
pub fn summarize(pieces: &[Piece], bronze_format_only: bool, use_weights: bool) -> MetricBlock {
    let mut rhythm_words = 0.0_f64;
    let mut contractions = 0.0_f64;
    let mut i_count = 0.0_f64;
    let mut sentence_obs: Vec<(f64, f64)> = Vec::new();
    let mut openers_and = 0.0_f64;
    let mut openers_but = 0.0_f64;
    let mut openers_so = 0.0_f64;
    let mut diction_words = 0.0_f64;
    let mut em_dashes = 0.0_f64;
    let mut questions = 0.0_f64;
    let mut diction_parts: Vec<String> = Vec::new();
    let mut phrase_sentences: Vec<(usize, f64, Vec<String>)> = Vec::new();
    let mut paragraph_obs: Vec<(f64, f64)> = Vec::new();

    for (piece_index, piece) in pieces.iter().enumerate() {
        let weight = if use_weights { piece.weight } else { 1.0 };
        if weight <= 0.0 {
            continue;
        }
        let measured = measure(&piece.text);
        let allowed = pools_for(piece, bronze_format_only);
        if allowed.contains(&Pool::Rhythm) {
            rhythm_words += (measured.words as f64) * weight;
            contractions += (measured.contractions as f64) * weight;
            i_count += (measured.i_count as f64) * weight;
            for &length in &measured.sentence_lengths {
                sentence_obs.push((length as f64, weight));
            }
            openers_and += (*measured.openers.get("and").unwrap_or(&0) as f64) * weight;
            openers_but += (*measured.openers.get("but").unwrap_or(&0) as f64) * weight;
            openers_so += (*measured.openers.get("so").unwrap_or(&0) as f64) * weight;
        }
        if allowed.contains(&Pool::Diction) {
            diction_words += (measured.words as f64) * weight;
            em_dashes += (measured.em_dashes as f64) * weight;
            questions += (measured.questions as f64) * weight;
            let cleaned_piece = strip_non_prose(&piece.text);
            if !cleaned_piece.trim().is_empty() {
                diction_parts.push(cleaned_piece);
            }
            for tokens in measured.sentence_tokens {
                phrase_sentences.push((piece_index, weight, tokens));
            }
        }
        if allowed.contains(&Pool::Format) {
            for &length in &measured.paragraph_lengths {
                paragraph_obs.push((length as f64, weight));
            }
        }
    }

    let (rhythm_sentences_f64, rhythm_sentences_num) = if sentence_obs.is_empty() {
        (0.0, PyNumber::Int(0))
    } else {
        let total: f64 = sentence_obs.iter().map(|&(_, w)| w).sum();
        (total, PyNumber::Float(round_half_to_even(total, 4)))
    };

    let format_paragraphs_num = if paragraph_obs.is_empty() {
        PyNumber::Int(0)
    } else {
        let total: f64 = paragraph_obs.iter().map(|&(_, w)| w).sum();
        PyNumber::Float(round_half_to_even(total, 4))
    };

    let diction_text = diction_parts.join("\n");
    let diction_empty = diction_text.trim().is_empty();
    let (ban_list, tells_in_use) = if !diction_empty {
        split_catalog(&diction_text)
    } else {
        (Vec::new(), Vec::new())
    };

    let opener_total = openers_and + openers_but + openers_so;
    let opener_share = if rhythm_sentences_f64 != 0.0 {
        Some(round_half_to_even(opener_total / rhythm_sentences_f64, 4))
    } else {
        None
    };
    let opener_rates = OpenerRates {
        and: if rhythm_sentences_f64 != 0.0 {
            Some(round_half_to_even(openers_and / rhythm_sentences_f64, 4))
        } else {
            None
        },
        but: if rhythm_sentences_f64 != 0.0 {
            Some(round_half_to_even(openers_but / rhythm_sentences_f64, 4))
        } else {
            None
        },
        so: if rhythm_sentences_f64 != 0.0 {
            Some(round_half_to_even(openers_so / rhythm_sentences_f64, 4))
        } else {
            None
        },
    };

    let metrics = Metrics {
        rhythm_words: round_half_to_even(rhythm_words, 4),
        rhythm_sentences: rhythm_sentences_num,
        diction_words: round_half_to_even(diction_words, 4),
        format_paragraphs: format_paragraphs_num,
        median_sentence_length: round_median(weighted_median(&sentence_obs)),
        sentence_length_distribution: distribution(&sentence_obs),
        contractions_per_1k: per_1k(contractions, rhythm_words),
        i_per_1k: per_1k(i_count, rhythm_words),
        em_dashes_per_1k: per_1k(em_dashes, diction_words),
        questions_per_1k: per_1k(questions, diction_words),
        median_paragraph_length: round_median(weighted_median(&paragraph_obs)),
        opener_share,
        openers: opener_rates,
    };

    MetricBlock {
        metrics,
        signature_phrases: signature_phrases(&phrase_sentences),
        ban_list,
        tells_in_use,
        diction_empty,
    }
}

/// Build the per-file metadata rows for `voice-stats.json`.
pub fn file_rows(pieces: &[Piece]) -> Vec<FileRow> {
    pieces
        .iter()
        .map(|piece| {
            let measured = measure(&piece.text);
            FileRow {
                path: piece.path.clone(),
                tier: piece.tier,
                kind: piece.kind,
                section: piece.section.clone(),
                weight: piece.weight,
                words: measured.words,
                learned: piece.learned,
                origin: piece.origin.clone(),
                confirmation: piece.confirmation.clone(),
                model: piece.model.clone(),
                tool: piece.tool.clone(),
            }
        })
        .collect()
}

/// Count prose, spoken, learned, and total pieces.
pub fn count_pieces(pieces: &[Piece]) -> PieceCounts {
    let mut prose = TierCounts {
        gold: 0,
        silver: 0,
        bronze: 0,
        edited: 0,
    };
    let mut spoken = TierCounts {
        gold: 0,
        silver: 0,
        bronze: 0,
        edited: 0,
    };
    let mut learned = 0usize;

    for piece in pieces {
        if piece.learned {
            learned += 1;
        }
        let target = match piece.kind {
            Kind::Prose => &mut prose,
            Kind::Spoken => &mut spoken,
        };
        match piece.tier {
            Tier::Gold => target.gold += 1,
            Tier::Silver => target.silver += 1,
            Tier::Bronze => target.bronze += 1,
            Tier::Edited => target.edited += 1,
        }
    }

    PieceCounts {
        prose,
        spoken,
        learned,
        total: pieces.len(),
    }
}

fn edited_weights(pieces: &[Piece]) -> (f64, PyNumber, PyNumber) {
    let writer: f64 = pieces
        .iter()
        .filter(|p| p.tier != Tier::Edited && p.kind == Kind::Prose)
        .map(|p| p.weight)
        .sum();
    let edited_iter: Vec<f64> = pieces
        .iter()
        .filter(|p| p.tier == Tier::Edited && p.kind == Kind::Prose)
        .map(|p| p.weight)
        .collect();
    if edited_iter.is_empty() {
        return (1.0, PyNumber::Int(0), PyNumber::Int(0));
    }
    let edited: f64 = edited_iter.into_iter().sum();
    if edited <= 0.0 || writer <= 0.0 {
        let rounded = PyNumber::Float(round_half_to_even(edited, 4));
        return (1.0, rounded, rounded);
    }
    let allowed = EDITED_MAX_SHARE * writer;
    if edited <= allowed {
        let rounded = PyNumber::Float(round_half_to_even(edited, 4));
        return (1.0, rounded, rounded);
    }
    (
        allowed / edited,
        PyNumber::Float(round_half_to_even(edited, 4)),
        PyNumber::Float(round_half_to_even(allowed, 4)),
    )
}

fn provenance_counts(pieces: &[Piece]) -> ProvenanceCounts {
    let mut counts = ProvenanceCounts {
        unaided: 0,
        writer_first: 0,
        ai_first: 0,
        unknown: 0,
    };
    for piece in pieces {
        match piece.origin.as_deref() {
            Some("unaided") => counts.unaided += 1,
            Some("writer-first") => counts.writer_first += 1,
            Some("ai-first") => counts.ai_first += 1,
            _ => counts.unknown += 1,
        }
    }
    counts
}

/// Compile full weighted/unweighted/tier/section statistics from discovered pieces.
pub fn compile_stats(
    pieces: &[Piece],
    weights: &IndexMap<Tier, f64>,
    gold_voice_minimum: usize,
    edits: Option<EditSummary>,
) -> CompiledStats {
    let gold_pieces = pieces
        .iter()
        .filter(|p| p.tier == Tier::Gold && p.kind == Kind::Prose)
        .count();
    let format_only = gold_pieces >= gold_voice_minimum;
    let (scale, edited_configured, edited_counted) = edited_weights(pieces);

    let counted: Vec<Piece> = if scale != 1.0 {
        pieces
            .iter()
            .map(|p| {
                if p.tier == Tier::Edited {
                    let mut copy = p.clone();
                    copy.weight *= scale;
                    copy
                } else {
                    p.clone()
                }
            })
            .collect()
    } else {
        pieces.to_vec()
    };

    let weighted = summarize(&counted, format_only, true);
    let unweighted = summarize(&counted, format_only, false);

    let mut by_tier = IndexMap::new();
    for tier in Tier::ALL {
        let subset: Vec<Piece> = counted
            .iter()
            .filter(|p| p.tier == tier && p.kind == Kind::Prose)
            .cloned()
            .collect();
        by_tier.insert(tier.as_str().to_string(), summarize(&subset, false, false));
    }
    let spoken_subset: Vec<Piece> = counted
        .iter()
        .filter(|p| p.kind == Kind::Spoken)
        .cloned()
        .collect();
    by_tier.insert(
        "spoken".to_string(),
        summarize(&spoken_subset, false, false),
    );

    let mut section_names: Vec<String> = pieces
        .iter()
        .filter_map(|p| p.section.as_ref().filter(|s| !s.is_empty()).cloned())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    section_names.sort();

    let mut sections = IndexMap::new();
    for name in section_names {
        let subset: Vec<Piece> = counted
            .iter()
            .filter(|p| p.section.as_deref() == Some(name.as_str()))
            .cloned()
            .collect();
        if !subset.iter().any(|p| p.tier != Tier::Edited) {
            continue;
        }
        let piece_count = subset.len();
        sections.insert(
            name,
            SectionBlock {
                pieces: piece_count,
                weighted: summarize(&subset, format_only, true),
                unweighted: summarize(&subset, format_only, false),
            },
        );
    }

    let edited_pieces = pieces
        .iter()
        .filter(|p| p.tier == Tier::Edited && p.kind == Kind::Prose)
        .count();

    let mut warnings: Vec<String> = Vec::new();
    if pieces.is_empty() {
        warnings
            .push("No sources yet. Add markdown files under corpus/ and run build again.".into());
    } else if weighted.diction_empty {
        warnings.push(
            "No written prose in the voice pool, so the ban list was left empty. Spoken lines do not decide bans."
                .into(),
        );
    }
    let diction_words = weighted.metrics.diction_words;
    if diction_words > 0.0 && diction_words < 1500.0 {
        warnings.push(
            "The written sample is under 1,500 words. The absent-tell list is provisional; \
             review hits in context rather than treating absence as a firm rule."
                .into(),
        );
    }
    if edited_pieces > 0 {
        warnings.push(format!(
            "{edited_pieces} AI-first final(s) are measured as edited, not gold. They record \
             what you changed, but they never set rhythm, phrases, or the ban list, and their \
             paragraph weight is capped. Run `ghostless promote <slug>` to count one as gold."
        ));
    }
    if scale != 1.0 {
        warnings.push(format!(
            "Edited paragraph weight was capped at {}% of your writer-authored prose ({edited_configured} configured, {edited_counted} counted).",
            (EDITED_MAX_SHARE * 100.0) as i64
        ));
    }
    let provenance = provenance_counts(pieces);
    if provenance.unknown > 0 {
        warnings.push(format!(
            "{} piece(s) have no recorded origin. A learned pair without one \
             is measured as edited, not gold. Add `provenance.origin` to its meta.json to \
             record where the first draft came from.",
            provenance.unknown
        ));
    }

    let edited_info = EditedPoolInfo {
        pieces: edited_pieces,
        configured_weight: edited_configured,
        counted_weight: edited_counted,
        max_share: EDITED_MAX_SHARE,
    };

    let mut weights_map = IndexMap::new();
    for (&k, &v) in weights {
        weights_map.insert(k.as_str().to_string(), v);
    }

    CompiledStats {
        schema_version: 1,
        weights: weights_map,
        gold_voice_minimum,
        gold_pieces,
        bronze_format_only: format_only,
        edited: edited_info,
        counts: count_pieces(&counted),
        provenance,
        files: file_rows(&counted),
        weighted,
        unweighted,
        by_tier,
        sections,
        warnings,
        edits: edits.unwrap_or_default(),
        generated_at: None,
        fail_under: None,
        overrides: None,
        placeholder: None,
        rules: None,
        checks: None,
        style: None,
        audience: None,
    }
}

/// Compute corpus sample-size confidence block from a stats JSON object.
pub fn corpus_confidence(stats: &Map<String, Value>, section: Option<&str>) -> CorpusConfidence {
    let block = unweighted_block(stats, section);
    let metrics = metrics_of(block);
    let words = count_value(metrics.and_then(|m| m.get("rhythmWords")));
    let written = count_value(metrics.and_then(|m| m.get("dictionWords")));
    let sentences = count_value(metrics.and_then(|m| m.get("rhythmSentences")));
    let pieces = piece_count(stats, section);

    let (level, note) = if written == 0 {
        (
            ConfidenceLevel::Low,
            "No written prose in the sample. Only rhythm targets can be compared; \
             add prose to corpus/ for a full score."
                .to_string(),
        )
    } else if words < CONFIDENCE_MIN_WORDS || pieces < CONFIDENCE_MIN_PIECES {
        (
            ConfidenceLevel::Low,
            format!(
                "Small sample: {words} measured words in {pieces} piece(s). \
                 Below {CONFIDENCE_MIN_WORDS} words or {CONFIDENCE_MIN_PIECES} pieces, \
                 treat the score as a smoke test, not a verdict."
            ),
        )
    } else if words < CONFIDENCE_HIGH_WORDS || pieces < CONFIDENCE_HIGH_PIECES {
        (
            ConfidenceLevel::Medium,
            format!(
                "Moderate sample: {words} measured words in {pieces} pieces. \
                 More gold writing would make the score steadier."
            ),
        )
    } else {
        (ConfidenceLevel::High, String::new())
    };

    CorpusConfidence {
        level,
        trustworthy: level != ConfidenceLevel::Low,
        pieces,
        words,
        written_words: written,
        sentences,
        minimums: ConfidenceMinimums {
            words: CONFIDENCE_MIN_WORDS,
            pieces: CONFIDENCE_MIN_PIECES,
        },
        note,
    }
}

fn unweighted_block<'a>(
    stats: &'a Map<String, Value>,
    section: Option<&str>,
) -> Option<&'a Map<String, Value>> {
    if let Some(sec) = section
        && !sec.is_empty()
        && let Some(sections) = as_mapping(stats.get("sections"))
        && let Some(entry) = as_mapping(sections.get(sec))
    {
        let block = as_mapping(entry.get("unweighted"));
        if block.is_some() && metrics_of(block).is_some_and(|m| !m.is_empty()) {
            return block;
        }
        let weighted = as_mapping(entry.get("weighted"));
        if weighted.is_some() && metrics_of(weighted).is_some_and(|m| !m.is_empty()) {
            return weighted;
        }
    }
    let block = as_mapping(stats.get("unweighted"));
    if block.is_some() && metrics_of(block).is_some_and(|m| !m.is_empty()) {
        return block;
    }
    as_mapping(stats.get("weighted"))
}

fn piece_count(stats: &Map<String, Value>, section: Option<&str>) -> usize {
    if let Some(sec) = section
        && !sec.is_empty()
        && let Some(sections) = as_mapping(stats.get("sections"))
        && let Some(entry) = as_mapping(sections.get(sec))
        && let Some(val) = entry.get("pieces").and_then(Value::as_f64)
    {
        return val.max(0.0) as usize;
    }
    if let Some(counts) = as_mapping(stats.get("counts"))
        && let Some(total) = counts.get("total").and_then(Value::as_f64)
    {
        return total.max(0.0) as usize;
    }
    if let Some(files) = stats.get("files").and_then(Value::as_array) {
        return files.len();
    }
    0
}

fn count_value(value: Option<&Value>) -> usize {
    let Some(v) = value.and_then(Value::as_f64) else {
        return 0;
    };
    round_half_to_even(v, 0).max(0.0) as usize
}
