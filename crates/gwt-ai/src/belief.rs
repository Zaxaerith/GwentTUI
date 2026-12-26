// SPDX-License-Identifier: GPL-3.0-only

//! Zero-leak belief sampler (`belief.rs`).
//!
//! Constructs deterministic, rule-consistent `MatchState` determinizations strictly from
//! the public/legal information exposed inside `BotView`. Never accesses hidden opponent
//! hands, deck orders, or authoritative match PRNG seeds.

use std::collections::BTreeMap;

use gwt_core::{
    BoardState, BotView, CardCatalog, CardDef, CardDefId, CardInstance, CardInstanceId, CardKind,
    CombatRow, Faction, INITIAL_MULLIGANS, LeaderAbility, MatchPhase, MatchState, Mulberry32,
    PendingEffect, PlayerState, RowSlot, RowSlotKind, RowState, Side, VisiblePendingEffect,
    WeatherCard, WeatherKind,
};

/// Mixes a 64-bit seed down to a non-zero 32-bit seed for `Mulberry32`.
#[must_use]
pub fn fold_seed_u32(seed: u64) -> u32 {
    let mixed = seed ^ seed.rotate_right(32) ^ 0x9E37_79B9_7F4A_7C15;
    let folded = (mixed as u32) ^ ((mixed >> 32) as u32);
    if folded == 0 { 0x6D2B_79F5 } else { folded }
}

/// Derives a deterministic base seed strictly from public fields of `BotView`.
#[must_use]
pub fn public_view_seed(view: &BotView) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |hash: &mut u64, v: u64| {
        *hash ^= v;
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    };
    mix(&mut h, u64::from(view.round));
    mix(&mut h, view.side.index() as u64);
    mix(&mut h, view.active_side.index() as u64);
    mix(&mut h, u64::from(view.ply));
    mix(&mut h, u64::from(view.gems[0]));
    mix(&mut h, u64::from(view.gems[1]));
    mix(&mut h, u64::from(view.totals[0]));
    mix(&mut h, u64::from(view.totals[1]));
    mix(&mut h, view.my_hand.len() as u64);
    mix(&mut h, view.opp_hand_count as u64);
    mix(&mut h, view.opp_deck_count as u64);
    for inst in &view.my_hand {
        mix(&mut h, u64::from(inst.def_id.0));
    }
    for &def_id in &view.opp_known_hand {
        mix(&mut h, u64::from(def_id.0));
    }
    h
}

/// Samples a single consistent hidden-world `MatchState` solely from `BotView`.
#[must_use]
pub fn sample_determinization(view: &BotView, catalog: &CardCatalog, seed: u64) -> MatchState {
    let mut rng = Mulberry32::new(fold_seed_u32(seed));
    let me = view.side;
    let opp = me.opponent();

    // Preserve all existing instance IDs from my_hand and board so action indices & IDs remain exact.
    let mut next_id: u32 = 1;
    for card in &view.my_hand {
        next_id = next_id.max(card.id.0.saturating_add(1));
    }
    for side_rows in &view.rows {
        for row in side_rows {
            for card in &row.cards {
                next_id = next_id.max(card.instance_id.0.saturating_add(1));
            }
        }
    }

    let mut alloc = |def_id: CardDefId| -> CardInstance {
        let id = CardInstanceId(next_id);
        next_id = next_id.wrapping_add(1).max(1);
        CardInstance { id, def_id }
    };

    // Reconstruct board rows and weather faithfully from public BotView.
    let mut board = BoardState::default();
    for s in Side::ALL {
        for row in CombatRow::ALL {
            let vrow = &view.rows[s.index()][row.index()];
            let slot = vrow.slot.map(|vs| {
                if vs.from_leader {
                    RowSlot::LeaderHorn
                } else {
                    let def_id = vs.def_id.unwrap_or_else(|| {
                        fallback_slot_card(catalog, vs.kind).unwrap_or(CardDefId(0))
                    });
                    RowSlot::Card {
                        instance: alloc(def_id),
                        slot_kind: vs.kind,
                    }
                }
            });
            let units = vrow
                .cards
                .iter()
                .map(|vc| CardInstance {
                    id: vc.instance_id,
                    def_id: vc.def_id,
                })
                .collect();
            board.rows[s.index()][row.index()] = RowState { slot, units };
        }
    }
    board.weather = view
        .weather
        .iter()
        .map(|vw| WeatherCard {
            instance: alloc(vw.def_id),
            owner: vw.owner,
            kind: vw.kind,
        })
        .collect();

    // Reconstruct graveyards in exact public order so PickGraveyard indices match BotView.
    let my_graveyard: Vec<CardInstance> = view.graveyards[me.index()]
        .iter()
        .copied()
        .map(&mut alloc)
        .collect();
    let opp_graveyard: Vec<CardInstance> = view.graveyards[opp.index()]
        .iter()
        .copied()
        .map(&mut alloc)
        .collect();

    // Reconstruct my_deck from unordered multiset and shuffle (never assumes real deck order).
    let mut my_deck = Vec::with_capacity(view.my_deck_len);
    for (&def_id, &count) in &view.my_deck_counts {
        for _ in 0..count {
            my_deck.push(alloc(def_id));
        }
    }
    if my_deck.len() < view.my_deck_len {
        let pad_id = fallback_unit_for_faction(catalog, view.factions[me.index()]);
        while my_deck.len() < view.my_deck_len {
            my_deck.push(alloc(pad_id));
        }
    }
    rng.shuffle(&mut my_deck);

    // Track opponent cards already publicly accounted for (respecting max_copies).
    let opp_faction = view.factions[opp.index()];
    let mut opp_used_counts: BTreeMap<CardDefId, usize> = BTreeMap::new();
    let mut opp_specials_seen: usize = 0;

    let mut note_opp_card = |def_id: CardDefId| {
        *opp_used_counts.entry(def_id).or_insert(0) += 1;
        if catalog
            .get(def_id)
            .is_some_and(CardDef::is_special_or_weather)
        {
            opp_specials_seen += 1;
        }
    };

    for &def_id in &view.graveyards[opp.index()] {
        note_opp_card(def_id);
    }
    for row in CombatRow::ALL {
        let vrow = &view.rows[opp.index()][row.index()];
        if let Some(vs) = vrow.slot
            && !vs.from_leader
            && let Some(def_id) = vs.def_id
        {
            note_opp_card(def_id);
        }
        for vc in &vrow.cards {
            if catalog.get(vc.def_id).is_some_and(|d| {
                !d.is_token() && (d.faction == opp_faction || d.faction == Faction::Neutral)
            }) {
                note_opp_card(vc.def_id);
            }
        }
    }
    for vw in &view.weather {
        if vw.owner == opp {
            note_opp_card(vw.def_id);
        }
    }

    // Seed opponent hand with legally observed cards first (`opp_known_hand`).
    let mut opp_hand = Vec::with_capacity(view.opp_hand_count);
    let mut my_known_opp_hand = Vec::with_capacity(view.opp_known_hand.len());
    for &def_id in view.opp_known_hand.iter().take(view.opp_hand_count) {
        let inst = alloc(def_id);
        opp_hand.push(inst);
        my_known_opp_hand.push(inst);
        note_opp_card(def_id);
    }

    // Build strictly public Bayesian opponent profile from BotView observations.
    let opp_profile = OpponentBeliefProfile::from_bot_view(view, catalog);

    // Build weighted prior candidate pool for unknown opponent hand + deck cards.
    let unknown_hand_slots = view.opp_hand_count.saturating_sub(opp_hand.len());
    let total_unknown = unknown_hand_slots + view.opp_deck_count;
    let sampled_defs = sample_opponent_pool(
        catalog,
        &opp_profile,
        &opp_used_counts,
        opp_specials_seen,
        total_unknown,
        &mut rng,
    );

    let mut sampled_iter = sampled_defs.into_iter();
    for _ in 0..unknown_hand_slots {
        if let Some(def_id) = sampled_iter.next() {
            opp_hand.push(alloc(def_id));
        }
    }
    let mut opp_deck = Vec::with_capacity(view.opp_deck_count);
    for _ in 0..view.opp_deck_count {
        if let Some(def_id) = sampled_iter.next() {
            opp_deck.push(alloc(def_id));
        }
    }
    rng.shuffle(&mut opp_hand);
    rng.shuffle(&mut opp_deck);

    // Construct PlayerStates in [P1, P2] order.
    let build_player = |side: Side,
                        hand: Vec<CardInstance>,
                        deck: Vec<CardInstance>,
                        graveyard: Vec<CardInstance>,
                        known_opponent_hand: Vec<CardInstance>| {
        let leader = view.leaders[side.index()];
        PlayerState {
            faction: view.factions[side.index()],
            leader: leader.def_id,
            leader_ability: leader.ability,
            leader_used: leader.used,
            leader_disabled: leader.disabled,
            gems: view.gems[side.index()],
            passed: view.passed[side.index()],
            hand,
            deck,
            graveyard,
            pending_next_round_spawns: Vec::new(),
            known_opponent_hand,
        }
    };

    let me_player = build_player(
        me,
        view.my_hand.clone(),
        my_deck,
        my_graveyard,
        my_known_opp_hand,
    );
    let opp_player = build_player(opp, opp_hand, opp_deck, opp_graveyard, Vec::new());

    let players = match me {
        Side::P1 => [me_player, opp_player],
        Side::P2 => [opp_player, me_player],
    };

    let pending_stack = reconstruct_pending_stack(view, catalog, &mut alloc);

    MatchState {
        phase: view.phase,
        round: view.round,
        active_side: view.active_side,
        round_starter: view.round_starter,
        players,
        board,
        pending_stack,
        round_history: view.round_history.clone(),
        rng,
        next_instance_id: next_id,
        ply: view.ply,
    }
}

/// Public-only Bayesian evidence profile inferred strictly from `BotView`.
///
/// Tracks observed opponent TightBond/Muster groups, row strength concentrations, spy/medic
/// tempo signals, berserker synergy, and public leader state without ever touching hidden zones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpponentBeliefProfile {
    pub opp_faction: Faction,
    pub opp_leader: LeaderAbility,
    pub opp_leader_used: bool,
    pub opp_leader_disabled: bool,
    pub seen_tight_bond_groups: BTreeMap<String, usize>,
    pub seen_muster_groups: BTreeMap<String, usize>,
    pub close_high_units: usize,
    pub close_non_hero_strength: u32,
    pub ranged_non_hero_strength: u32,
    pub siege_non_hero_strength: u32,
    pub opp_spies_played: usize,
    pub spies_on_opp_side: usize,
    pub medics_seen: usize,
    pub berserkers_seen: usize,
    pub weather_seen: usize,
}

impl OpponentBeliefProfile {
    /// Extracts opponent deck & archetype evidence strictly from public `BotView` fields.
    #[must_use]
    pub fn from_bot_view(view: &BotView, catalog: &CardCatalog) -> Self {
        let me = view.side;
        let opp = me.opponent();
        let me_faction = view.factions[me.index()];
        let opp_faction = view.factions[opp.index()];
        let opp_leader_pub = view.leaders[opp.index()];

        let mut profile = Self {
            opp_faction,
            opp_leader: opp_leader_pub.ability,
            opp_leader_used: opp_leader_pub.used,
            opp_leader_disabled: opp_leader_pub.disabled,
            seen_tight_bond_groups: BTreeMap::new(),
            seen_muster_groups: BTreeMap::new(),
            close_high_units: 0,
            close_non_hero_strength: 0,
            ranged_non_hero_strength: 0,
            siege_non_hero_strength: 0,
            opp_spies_played: 0,
            spies_on_opp_side: 0,
            medics_seen: 0,
            berserkers_seen: 0,
            weather_seen: 0,
        };

        // 1. Opponent graveyard (units/specials that resolved on opponent's side).
        for &def_id in &view.graveyards[opp.index()] {
            if let Some(def) = catalog.get(def_id) {
                if def.has_spy() {
                    profile.spies_on_opp_side += 1;
                    if opp_faction != me_faction && def.faction == opp_faction {
                        profile.opp_spies_played += 1;
                    }
                } else if !def.is_token()
                    && (def.faction == opp_faction || def.faction == Faction::Neutral)
                {
                    profile.observe_card(def, None);
                }
            }
        }

        // 2. Opponent board rows & slots.
        for row in CombatRow::ALL {
            let vrow = &view.rows[opp.index()][row.index()];
            if let Some(vs) = vrow.slot
                && !vs.from_leader
                && let Some(def_id) = vs.def_id
                && let Some(def) = catalog.get(def_id)
            {
                profile.observe_card(def, Some(row));
            }
            for vc in &vrow.cards {
                if let Some(def) = catalog.get(vc.def_id) {
                    if def.has_spy() {
                        // A spy standing on opponent's board is a live Decoy target for opponent.
                        profile.spies_on_opp_side += 1;
                    } else if !def.is_token()
                        && (def.faction == opp_faction || def.faction == Faction::Neutral)
                    {
                        profile.observe_card(def, Some(row));
                    }
                }
            }
        }

        // 3. Spies played by opponent land on OUR board (and later our graveyard).
        for row in CombatRow::ALL {
            for vc in &view.rows[me.index()][row.index()].cards {
                if let Some(def) = catalog.get(vc.def_id)
                    && def.has_spy()
                {
                    profile.opp_spies_played += 1;
                }
            }
        }
        if opp_faction != me_faction {
            for &def_id in &view.graveyards[me.index()] {
                if let Some(def) = catalog.get(def_id)
                    && def.has_spy()
                    && def.faction == opp_faction
                {
                    profile.opp_spies_played += 1;
                }
            }
        }

        // 4. Active weather owned by opponent.
        for vw in &view.weather {
            if vw.owner == opp
                && let Some(def) = catalog.get(vw.def_id)
            {
                profile.observe_card(def, None);
            }
        }

        // 5. Legally observed opponent hand cards (`opp_known_hand`, e.g., Emhyr reveal / decoy).
        for &def_id in view.opp_known_hand.iter().take(view.opp_hand_count) {
            if let Some(def) = catalog.get(def_id) {
                if def.has_spy() {
                    profile.opp_spies_played += 1;
                }
                profile.observe_card(def, None);
            }
        }

        profile
    }

    fn observe_card(&mut self, def: &CardDef, placed_row: Option<CombatRow>) {
        if let Some(group) = def.tight_bond_group() {
            *self
                .seen_tight_bond_groups
                .entry(group.to_string())
                .or_insert(0) += 1;
        }
        if let Some(group) = card_muster_correlation_group(def) {
            *self
                .seen_muster_groups
                .entry(group.to_string())
                .or_insert(0) += 1;
        }
        if def.has_medic() {
            self.medics_seen += 1;
        }
        if def.berserker_token().is_some() {
            self.berserkers_seen += 1;
        }
        if def.weather_kind().is_some() {
            self.weather_seen += 1;
        }
        if def.kind == CardKind::Unit && !def.is_hero && !def.has_spy() {
            let row = placed_row.or_else(|| def.rows.first().copied());
            let base = u32::from(def.base_strength);
            match row {
                Some(CombatRow::Close) => {
                    self.close_non_hero_strength += base;
                    if def.base_strength >= 5 {
                        self.close_high_units += 1;
                    }
                }
                Some(CombatRow::Ranged) => {
                    self.ranged_non_hero_strength += base;
                }
                Some(CombatRow::Siege) => {
                    self.siege_non_hero_strength += base;
                }
                None => {}
            }
        }
    }

    #[must_use]
    pub const fn heavy_close(&self) -> bool {
        self.close_high_units >= 2 || self.close_non_hero_strength >= 14
    }

    #[must_use]
    pub const fn heavy_ranged(&self) -> bool {
        self.ranged_non_hero_strength >= 14
    }

    #[must_use]
    pub const fn heavy_siege(&self) -> bool {
        self.siege_non_hero_strength >= 14
    }

    #[must_use]
    pub const fn spy_evidence(&self) -> usize {
        self.opp_spies_played + self.spies_on_opp_side
    }
}

fn card_muster_correlation_group(card: &CardDef) -> Option<&str> {
    card.muster_group()
        .or(card.muster_target_group.as_deref())
        .or(match card.slug.as_str() {
            "roach" => Some("roach"),
            "clan_drummond_shield_maiden" => Some("clan_drummond_shield_maiden"),
            _ => None,
        })
}

fn sample_opponent_pool(
    catalog: &CardCatalog,
    profile: &OpponentBeliefProfile,
    used_counts: &BTreeMap<CardDefId, usize>,
    specials_seen: usize,
    needed: usize,
    rng: &mut Mulberry32,
) -> Vec<CardDefId> {
    if needed == 0 {
        return Vec::new();
    }

    let opp_faction = profile.opp_faction;
    let mut unit_pool: Vec<(CardDefId, u32)> = Vec::new();
    let mut special_pool: Vec<(CardDefId, u32)> = Vec::new();

    for card in catalog.cards() {
        if !card.deckable || card.is_leader() || card.is_token() {
            continue;
        }
        if card.faction != opp_faction && card.faction != Faction::Neutral {
            continue;
        }
        let used = used_counts.get(&card.id).copied().unwrap_or(0);
        let remaining = usize::from(card.max_copies).saturating_sub(used);
        if remaining == 0 {
            continue;
        }

        let weight = card_sampling_weight(card, profile);
        for _ in 0..remaining {
            if card.kind == CardKind::Unit {
                unit_pool.push((card.id, weight));
            } else {
                special_pool.push((card.id, weight));
            }
        }
    }

    // Standard Witcher 3 decks carry ~20-26% specials, hard-capped at 10 total specials.
    let max_extra_specials = 10usize.saturating_sub(specials_seen);
    let target_specials = ((needed + 3) / 5)
        .min(max_extra_specials)
        .min(special_pool.len());

    let mut chosen = Vec::with_capacity(needed);

    // Draw specials without replacement using weighted selection.
    for _ in 0..target_specials {
        if let Some(id) = draw_weighted(&mut special_pool, rng) {
            chosen.push(id);
        }
    }

    // Draw remaining cards from units first.
    while chosen.len() < needed {
        if let Some(id) = draw_weighted(&mut unit_pool, rng) {
            chosen.push(id);
        } else if specials_seen + target_specials < 10
            && let Some(id) = draw_weighted(&mut special_pool, rng)
        {
            chosen.push(id);
        } else {
            break;
        }
    }

    // Graceful fallback for exotic custom states where opponent deck exceeds canonical copies.
    if chosen.len() < needed {
        let fallback = fallback_unit_for_faction(catalog, opp_faction);
        while chosen.len() < needed {
            chosen.push(fallback);
        }
    }

    rng.shuffle(&mut chosen);
    chosen
}

fn draw_weighted(pool: &mut Vec<(CardDefId, u32)>, rng: &mut Mulberry32) -> Option<CardDefId> {
    if pool.is_empty() {
        return None;
    }
    let total_weight: u32 = pool.iter().map(|&(_, w)| w.max(1)).sum();
    if total_weight == 0 {
        let idx = rng.next_usize_bound(pool.len());
        return Some(pool.swap_remove(idx).0);
    }
    let mut ticket = rng.next_u32_bound(total_weight);
    for idx in 0..pool.len() {
        let w = pool[idx].1.max(1);
        if ticket < w {
            return Some(pool.swap_remove(idx).0);
        }
        ticket -= w;
    }
    Some(pool.swap_remove(pool.len() - 1).0)
}

/// Computes the Bayesian sampling weight for an unseen candidate `card` given public `profile`.
#[must_use]
pub fn card_sampling_weight(card: &CardDef, profile: &OpponentBeliefProfile) -> u32 {
    let opp_faction = profile.opp_faction;
    let mut w: u32 = if card.faction == opp_faction { 14 } else { 7 };

    // Base Witcher 3 deckbuilding prior.
    if card.has_spy() {
        w += 18;
    }
    if card.is_decoy() || card.has_scorch_global() || card.has_row_horn() {
        w += 12;
    }
    if card.is_hero {
        w += 10;
    }
    if card.has_medic() || card.tight_bond_group().is_some() || card.has_morale_boost() {
        w += 9;
    }
    if card.muster_group().is_some() || card.has_unit_horn() || card.scorch_row().is_some() {
        w += 7;
    }
    w += u32::from(card.base_strength).min(10);

    // Faction archetype prior.
    match opp_faction {
        Faction::NorthernRealms => {
            if card.tight_bond_group().is_some() || card.rows.contains(&CombatRow::Siege) {
                w += 4;
            }
            if card.has_spy() || card.has_medic() || card.has_row_horn() {
                w += 4;
            }
        }
        Faction::Nilfgaard => {
            if card.has_spy() || card.has_medic() || card.is_decoy() {
                w += 6;
            }
            if card.tight_bond_group().is_some() || card.has_scorch_global() {
                w += 3;
            }
        }
        Faction::ScoiaTael => {
            if card.is_agile() || card.has_medic() || card.muster_group().is_some() {
                w += 5;
            }
            if card.is_decoy() || card.has_scorch_global() || card.has_row_horn() {
                w += 4;
            }
        }
        Faction::Monsters => {
            if card_muster_correlation_group(card).is_some() {
                w += 8;
            }
            if card.has_row_horn() || card.weather_kind() == Some(WeatherKind::Clear) {
                w += 5;
            }
            if card.weather_kind() == Some(WeatherKind::Frost) {
                w = w.saturating_sub(4);
            }
        }
        Faction::Skellige => {
            if card.tight_bond_group().is_some()
                || card.berserker_token().is_some()
                || card.has_row_mardroeme()
                || card.has_unit_mardroeme()
            {
                w += 7;
            }
            if card.has_medic() || card.weather_kind() == Some(WeatherKind::SkelligeStorm) {
                w += 4;
            }
        }
        Faction::Neutral => {}
    }

    // Bayesian likelihood update 1: correlated TightBond group members.
    if let Some(group) = card.tight_bond_group()
        && let Some(&seen) = profile.seen_tight_bond_groups.get(group)
        && seen > 0
    {
        let mult = u32::try_from(seen.min(2)).unwrap_or(2);
        w += 28 + 8 * mult;
    }

    // Bayesian likelihood update 2: correlated Muster group members (bidirectional & one-way).
    if let Some(group) = card_muster_correlation_group(card)
        && let Some(&seen) = profile.seen_muster_groups.get(group)
        && seen > 0
    {
        let mult = u32::try_from(seen.min(2)).unwrap_or(2);
        w += 24 + 6 * mult;
    }

    // Bayesian likelihood update 3: row-strength concentration -> Horn / Clear Weather vs self-harming weather.
    if profile.heavy_close() {
        if card.has_row_horn() || card.has_unit_horn() {
            w += 18;
        }
        if card.weather_kind() == Some(WeatherKind::Clear) {
            w += 18;
        }
        if card.weather_kind() == Some(WeatherKind::Frost) {
            w = w.saturating_sub(8);
        }
    }
    if profile.heavy_ranged() {
        if card.has_row_horn() || card.has_unit_horn() {
            w += 12;
        }
        if card.weather_kind() == Some(WeatherKind::Clear) {
            w += 12;
        }
        if card.weather_kind() == Some(WeatherKind::Fog) {
            w = w.saturating_sub(6);
        }
    }
    if profile.heavy_siege() {
        if card.has_row_horn() || card.has_unit_horn() {
            w += 12;
        }
        if card.weather_kind() == Some(WeatherKind::Clear) {
            w += 12;
        }
        if card.weather_kind() == Some(WeatherKind::Rain) {
            w = w.saturating_sub(6);
        }
    }

    // Bayesian likelihood update 4: Spy tempo -> higher Decoy, Medic, and Spy priors.
    let spy_ev = profile.spy_evidence();
    if spy_ev > 0 {
        let spy_n = u32::try_from(spy_ev.min(3)).unwrap_or(3);
        if card.is_decoy() {
            w += 16 + 6 * spy_n;
        }
        if card.has_medic() {
            w += 14 + 5 * spy_n;
        }
        if card.has_spy() {
            w += 8 + 4 * spy_n;
        }
    }

    // Bayesian likelihood update 5: Berserkers -> higher Mardroeme prior; Weather/Medic tempo.
    if profile.berserkers_seen > 0 && (card.has_row_mardroeme() || card.has_unit_mardroeme()) {
        w += 24;
    }
    if profile.weather_seen > 0 && card.weather_kind() == Some(WeatherKind::Clear) {
        w += 6;
    }
    if profile.medics_seen > 0 && (card.is_decoy() || card.has_medic()) {
        w += 6;
    }

    // Bayesian likelihood update 6: Public leader synergy.
    if !profile.opp_leader_used && !profile.opp_leader_disabled {
        if let Some(target_wk) = profile.opp_leader.fixed_deck_weather()
            && card.weather_kind() == Some(target_wk)
        {
            w += 22;
        } else if profile.opp_leader == LeaderAbility::EredinKingOfTheWildHunt
            && card.weather_kind().is_some()
        {
            w += 10;
        }
    }
    if profile.opp_leader == LeaderAbility::KingBran
        && !profile.opp_leader_disabled
        && let Some(wk) = card.weather_kind()
        && wk != WeatherKind::Clear
    {
        w += 6;
    }

    w.max(1)
}

fn fallback_slot_card(catalog: &CardCatalog, kind: RowSlotKind) -> Option<CardDefId> {
    catalog
        .cards()
        .iter()
        .find(|c| match kind {
            RowSlotKind::Horn => c.has_row_horn(),
            RowSlotKind::Mardroeme => c.has_row_mardroeme(),
        })
        .map(|c| c.id)
}

fn fallback_unit_for_faction(catalog: &CardCatalog, faction: Faction) -> CardDefId {
    catalog
        .cards()
        .iter()
        .find(|c| c.kind == CardKind::Unit && c.deckable && c.faction == faction)
        .or_else(|| {
            catalog
                .cards()
                .iter()
                .find(|c| c.kind == CardKind::Unit && c.deckable)
        })
        .map_or(CardDefId(0), |c| c.id)
}

fn reconstruct_pending_stack<F>(
    view: &BotView,
    catalog: &CardCatalog,
    alloc: &mut F,
) -> Vec<PendingEffect>
where
    F: FnMut(CardDefId) -> CardInstance,
{
    let Some(pending) = &view.pending else {
        return Vec::new();
    };
    let me = view.side;
    let opp = me.opponent();

    match pending {
        VisiblePendingEffect::ScoiaTaelFirstTurn => vec![
            PendingEffect::Mulligan {
                side: Side::P2,
                remaining: INITIAL_MULLIGANS,
                replaced_ids: Vec::new(),
            },
            PendingEffect::Mulligan {
                side: Side::P1,
                remaining: INITIAL_MULLIGANS,
                replaced_ids: Vec::new(),
            },
            PendingEffect::ScoiaTaelFirstTurn { chooser: me },
        ],
        VisiblePendingEffect::Mulligan { remaining } => {
            let mut stack = Vec::with_capacity(2);
            if me == Side::P1 && view.phase == MatchPhase::Setup {
                stack.push(PendingEffect::Mulligan {
                    side: opp,
                    remaining: INITIAL_MULLIGANS,
                    replaced_ids: Vec::new(),
                });
            }
            stack.push(PendingEffect::Mulligan {
                side: me,
                remaining: *remaining,
                replaced_ids: Vec::new(),
            });
            stack
        }
        VisiblePendingEffect::ChooseAgileRow { card_def_id, .. } => {
            vec![PendingEffect::ChooseAgileRow {
                side: me,
                card: alloc(*card_def_id),
                trigger_abilities: true,
                end_turn_on_complete: true,
            }]
        }
        VisiblePendingEffect::ChooseRowSlot { slot_kind, .. } => {
            let def_id = fallback_slot_card(catalog, *slot_kind).unwrap_or(CardDefId(0));
            vec![PendingEffect::ChooseRowSlot {
                side: me,
                card: alloc(def_id),
                slot_kind: *slot_kind,
            }]
        }
        VisiblePendingEffect::ChooseDecoyTarget => {
            let decoy_id = catalog
                .cards()
                .iter()
                .find(|c| c.is_decoy())
                .map_or(CardDefId(0), |c| c.id);
            vec![PendingEffect::ChooseDecoyTarget {
                side: me,
                decoy_card: alloc(decoy_id),
            }]
        }
        VisiblePendingEffect::ChooseMedicTarget { chain_depth } => {
            vec![PendingEffect::ChooseMedicTarget {
                side: me,
                chain_depth: *chain_depth,
            }]
        }
        VisiblePendingEffect::ChooseGraveyardToHand { source_side } => {
            vec![PendingEffect::ChooseGraveyardToHand {
                side: me,
                source_side: *source_side,
            }]
        }
        VisiblePendingEffect::ChooseDiscardCards {
            remaining,
            then_draw_from_deck,
        } => {
            vec![PendingEffect::ChooseDiscardCards {
                side: me,
                remaining: *remaining,
                then_draw_from_deck: *then_draw_from_deck,
            }]
        }
        VisiblePendingEffect::ChooseDeckCard { .. } => {
            vec![PendingEffect::ChooseDeckCard { side: me }]
        }
        VisiblePendingEffect::ChooseDeckWeather { .. } => {
            vec![PendingEffect::ChooseDeckWeather { side: me }]
        }
        VisiblePendingEffect::AcknowledgeRevealedHand { revealed } => {
            let cards = revealed.iter().copied().map(alloc).collect();
            vec![PendingEffect::AcknowledgeRevealedHand {
                side: me,
                revealed: cards,
            }]
        }
        VisiblePendingEffect::OpponentChoosing { .. } => Vec::new(),
    }
}
