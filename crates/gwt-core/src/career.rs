// SPDX-License-Identifier: GPL-3.0-only
//! Continent career progression, card collection inventory, "A Miraculous Guide to Gwent"
//! missing-card tracker, shop economy, and dual 4-round elimination tournaments (`docs/08`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cards::{CardCatalog, DeckList, DeckValidationError, DeckValidator};
use crate::rng::Mulberry32;
use crate::types::{CardDefId, Faction};
use crate::world::{RandomPoolKind, TournamentId, UnlockRule, WorldCatalog};

pub const CAREER_SCHEMA_VERSION: u8 = 1;

/// Per-card ownership counts across the player's career collection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    pub owned: BTreeMap<CardDefId, u8>,
}

impl Inventory {
    #[must_use]
    pub fn count(&self, id: CardDefId) -> u8 {
        self.owned.get(&id).copied().unwrap_or(0)
    }

    /// Adds `delta` copies of `id`, capped at `CardDef::max_copies` when `catalog` is provided.
    /// Returns the actual number of copies added.
    pub fn add_card(&mut self, id: CardDefId, delta: u8, catalog: &CardCatalog) -> u8 {
        let max_copies = catalog.get(id).map_or(0, |c| c.max_copies);
        if max_copies == 0 || delta == 0 {
            return 0;
        }
        let current = self.count(id);
        let new_val = current.saturating_add(delta).min(max_copies);
        let added = new_val.saturating_sub(current);
        if new_val > 0 {
            self.owned.insert(id, new_val);
        }
        added
    }

    #[must_use]
    pub fn total_copies_owned(&self) -> u32 {
        self.owned.values().map(|&c| u32::from(c)).sum()
    }

    #[must_use]
    pub fn unique_cards_owned(&self) -> usize {
        self.owned.values().filter(|&&c| c > 0).count()
    }

    /// Computes missing copies for a specific `CardDefId` relative to its canonical `max_copies`.
    #[must_use]
    pub fn missing_copies(&self, id: CardDefId, catalog: &CardCatalog) -> u8 {
        let max_copies = catalog.get(id).map_or(0, |c| c.max_copies);
        max_copies.saturating_sub(self.count(id))
    }
}

/// Real-time missing-card report matching the Witcher 3 "A Miraculous Guide to Gwent".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiraculousGuideReport {
    /// Missing guaranteed-drop and shop cards grouped by region ID.
    pub missing_by_region: BTreeMap<String, u16>,
    /// Remaining unpurchased shop copies across all regions.
    pub missing_shop_cards: u16,
    /// Remaining uncollected cards in the base unnamed-merchant random reward pool.
    pub missing_base_random_pool: u16,
    /// Remaining uncollected cards in the Skellige random reward pool.
    pub missing_skellige_random_pool: u16,
    /// Total remaining missing copies across all collectible cards in the catalog.
    pub total_missing_collectible: u16,
    /// Total collectible copies across the entire catalog.
    pub total_collectible: u16,
}

/// State of a 4-round elimination tournament (Passiflora High Stakes or Beauclair Tournament).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TournamentProgress {
    /// Number of consecutive rounds won in the current active run (`0..=4`).
    pub current_round: u8,
    pub active: bool,
    pub completed: bool,
    pub best_round_reached: u8,
    pub attempts: u16,
}

impl TournamentProgress {
    /// Records the outcome of the current tournament round.
    ///
    /// Strict elimination rule (`docs/08 §2.3`): losing ANY round immediately resets
    /// `current_round` back to `0` and ends the active run!
    pub fn record_round_result(&mut self, won: bool, total_rounds: u8) -> TournamentRoundOutcome {
        if won {
            self.current_round = self.current_round.saturating_add(1);
            if self.current_round > self.best_round_reached {
                self.best_round_reached = self.current_round;
            }
            if self.current_round >= total_rounds {
                self.completed = true;
                self.active = false;
                TournamentRoundOutcome::Champion
            } else {
                TournamentRoundOutcome::Advanced {
                    next_round: self.current_round,
                }
            }
        } else {
            self.current_round = 0;
            self.active = false;
            TournamentRoundOutcome::EliminatedAndReset
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TournamentRoundOutcome {
    Advanced { next_round: u8 },
    Champion,
    EliminatedAndReset,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpcMatchReward {
    pub crowns_earned: u32,
    pub awarded_cards: Vec<CardDefId>,
    pub first_time_defeat: bool,
}

#[derive(Debug, Error)]
pub enum CareerError {
    #[error("unknown shop offer '{0}'")]
    UnknownOffer(String),
    #[error("shop offer '{0}' is out of stock")]
    OutOfStock(String),
    #[error("insufficient crowns: need {needed}, have {available}")]
    InsufficientCrowns { needed: u32, available: u32 },
    #[error("unknown npc '{0}'")]
    UnknownNpc(String),
    #[error("unknown tournament '{0:?}'")]
    UnknownTournament(TournamentId),
    #[error("tournament '{tournament:?}' requires a {required} deck, got {actual}")]
    WrongTournamentFaction {
        tournament: TournamentId,
        required: Faction,
        actual: Faction,
    },
    #[error("deck is invalid for tournament entry: {0:?}")]
    InvalidTournamentDeck(Vec<DeckValidationError>),
    #[error("tournament '{0:?}' is not currently active")]
    TournamentNotActive(TournamentId),
}

/// Persistent Continent career state (`career.v1.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CareerState {
    pub schema_version: u8,
    pub crowns: u32,
    pub inventory: Inventory,
    pub saved_decks: BTreeMap<Faction, DeckList>,
    pub active_faction: Faction,
    pub defeated_npcs: BTreeSet<String>,
    pub npc_wins: BTreeMap<String, u32>,
    pub npc_losses: BTreeMap<String, u32>,
    pub purchased_offers: BTreeMap<String, u8>,
    pub tournaments: BTreeMap<TournamentId, TournamentProgress>,
    pub random_pool_rng_state: u32,
}

impl CareerState {
    /// Initializes a new career with a starting inventory, active Northern Realms deck, and seed.
    #[must_use]
    pub fn new(
        starter_deck: DeckList,
        starter_inventory: Inventory,
        starting_crowns: u32,
        seed: u32,
    ) -> Self {
        let active_faction = starter_deck.faction;
        let mut saved_decks = BTreeMap::new();
        saved_decks.insert(active_faction, starter_deck);
        Self {
            schema_version: CAREER_SCHEMA_VERSION,
            crowns: starting_crowns,
            inventory: starter_inventory,
            saved_decks,
            active_faction,
            defeated_npcs: BTreeSet::new(),
            npc_wins: BTreeMap::new(),
            npc_losses: BTreeMap::new(),
            purchased_offers: BTreeMap::new(),
            tournaments: BTreeMap::new(),
            random_pool_rng_state: seed,
        }
    }

    #[must_use]
    pub fn total_wins(&self) -> u16 {
        let sum: u32 = self.npc_wins.values().copied().sum();
        u16::try_from(sum).unwrap_or(u16::MAX)
    }

    #[must_use]
    pub fn region_unique_wins(&self, region_id: &str, world: &WorldCatalog) -> u16 {
        let Some(region) = world.region(region_id) else {
            return 0;
        };
        let count = region
            .npcs
            .iter()
            .filter(|npc| self.defeated_npcs.contains(&npc.id))
            .count();
        u16::try_from(count).unwrap_or(u16::MAX)
    }

    #[must_use]
    pub fn is_rule_satisfied(&self, rule: &UnlockRule, world: &WorldCatalog) -> bool {
        match rule {
            UnlockRule::Initial => true,
            UnlockRule::DefeatNpc { npc_id } => self.defeated_npcs.contains(npc_id),
            UnlockRule::RegionWins {
                region_id,
                min_wins,
            } => self.region_unique_wins(region_id, world) >= *min_wins,
            UnlockRule::TotalWins { min_wins } => self.total_wins() >= *min_wins,
            UnlockRule::CompleteTournament { tournament_id } => self
                .tournaments
                .get(tournament_id)
                .is_some_and(|t| t.completed),
            UnlockRule::AnyOf { rules } => rules.iter().any(|r| self.is_rule_satisfied(r, world)),
            UnlockRule::AllOf { rules } => rules.iter().all(|r| self.is_rule_satisfied(r, world)),
        }
    }

    #[must_use]
    pub fn is_region_unlocked(&self, region_id: &str, world: &WorldCatalog) -> bool {
        world
            .region(region_id)
            .is_some_and(|region| self.is_rule_satisfied(&region.unlock, world))
    }

    /// Computes "A Miraculous Guide to Gwent" missing-card statistics.
    #[must_use]
    pub fn miraculous_guide(
        &self,
        catalog: &CardCatalog,
        world: &WorldCatalog,
    ) -> MiraculousGuideReport {
        let mut missing_by_region: BTreeMap<String, u16> = BTreeMap::new();
        for region in &world.regions {
            missing_by_region.insert(region.id.clone(), 0);
        }

        // Count undefeated guaranteed NPC drops per region
        for region in &world.regions {
            let mut region_missing = 0u16;
            for npc in &region.npcs {
                if let Some(card_id) = npc.guaranteed_drop
                    && !self.defeated_npcs.contains(&npc.id)
                    && self.inventory.missing_copies(card_id, catalog) > 0
                {
                    region_missing = region_missing.saturating_add(1);
                }
            }
            missing_by_region.insert(region.id.clone(), region_missing);
        }

        // Count remaining unpurchased tournament round reward cards per region
        for tournament in &world.tournaments {
            let prog = self
                .tournaments
                .get(&tournament.id)
                .copied()
                .unwrap_or_default();
            for round in &tournament.rounds {
                if let Some(card_id) = round.reward_card
                    && !prog.completed
                    && round.round_index >= prog.best_round_reached
                    && self.inventory.missing_copies(card_id, catalog) > 0
                {
                    let entry = missing_by_region
                        .entry(tournament.region_id.clone())
                        .or_insert(0);
                    *entry = entry.saturating_add(1);
                }
            }
        }

        // Count remaining shop stock per region & overall
        let mut missing_shop_cards = 0u16;
        for offer in &world.shops {
            let bought = self.purchased_offers.get(&offer.id).copied().unwrap_or(0);
            let remaining_stock = offer.stock.saturating_sub(bought);
            let still_needed = self
                .inventory
                .missing_copies(offer.card_def_id, catalog)
                .min(remaining_stock);
            if still_needed > 0 {
                missing_shop_cards = missing_shop_cards.saturating_add(u16::from(still_needed));
                let entry = missing_by_region
                    .entry(offer.region_id.clone())
                    .or_insert(0);
                *entry = entry.saturating_add(u16::from(still_needed));
            }
        }

        // Count remaining uncollected cards in random merchant pools
        let count_pool_missing = |pool: &[CardDefId]| -> u16 {
            let mut pool_counts: BTreeMap<CardDefId, u8> = BTreeMap::new();
            for &id in pool {
                let e = pool_counts.entry(id).or_insert(0);
                *e = e.saturating_add(1);
            }
            pool_counts
                .into_iter()
                .map(|(id, pool_cap)| {
                    u16::from(self.inventory.missing_copies(id, catalog).min(pool_cap))
                })
                .sum()
        };

        let missing_base_random_pool = count_pool_missing(&world.base_random_pool);
        let missing_skellige_random_pool = count_pool_missing(&world.skellige_random_pool);

        let mut total_collectible = 0u16;
        let mut total_missing_collectible = 0u16;
        for card in catalog.cards() {
            if card.is_token() || card.max_copies == 0 {
                continue;
            }
            total_collectible = total_collectible.saturating_add(u16::from(card.max_copies));
            let missing = self.inventory.missing_copies(card.id, catalog);
            total_missing_collectible =
                total_missing_collectible.saturating_add(u16::from(missing));
        }

        MiraculousGuideReport {
            missing_by_region,
            missing_shop_cards,
            missing_base_random_pool,
            missing_skellige_random_pool,
            total_missing_collectible,
            total_collectible,
        }
    }

    /// Purchases one copy of a shop offer using crowns.
    pub fn buy_shop_offer(
        &mut self,
        offer_id: &str,
        world: &WorldCatalog,
        catalog: &CardCatalog,
    ) -> Result<CardDefId, CareerError> {
        let offer = world
            .shop_offer(offer_id)
            .ok_or_else(|| CareerError::UnknownOffer(offer_id.to_string()))?;
        let bought = self.purchased_offers.get(offer_id).copied().unwrap_or(0);
        if bought >= offer.stock {
            return Err(CareerError::OutOfStock(offer_id.to_string()));
        }
        if self.crowns < offer.price {
            return Err(CareerError::InsufficientCrowns {
                needed: offer.price,
                available: self.crowns,
            });
        }
        self.crowns -= offer.price;
        self.purchased_offers
            .insert(offer_id.to_string(), bought + 1);
        self.inventory.add_card(offer.card_def_id, 1, catalog);
        Ok(offer.card_def_id)
    }

    /// Records the result of a match against a Continent NPC, awarding crowns and drops.
    pub fn record_npc_match(
        &mut self,
        npc_id: &str,
        won: bool,
        world: &WorldCatalog,
        catalog: &CardCatalog,
    ) -> Result<NpcMatchReward, CareerError> {
        let npc = world
            .npc(npc_id)
            .ok_or_else(|| CareerError::UnknownNpc(npc_id.to_string()))?;

        if !won {
            *self.npc_losses.entry(npc_id.to_string()).or_insert(0) += 1;
            return Ok(NpcMatchReward {
                crowns_earned: 0,
                awarded_cards: Vec::new(),
                first_time_defeat: false,
            });
        }

        *self.npc_wins.entry(npc_id.to_string()).or_insert(0) += 1;
        let first_time_defeat = self.defeated_npcs.insert(npc_id.to_string());
        self.crowns = self.crowns.saturating_add(npc.crown_reward);
        let mut awarded_cards = Vec::new();

        if first_time_defeat {
            if let Some(card_id) = npc.guaranteed_drop
                && self.inventory.add_card(card_id, 1, catalog) > 0
            {
                awarded_cards.push(card_id);
            }
            if let Some(pool_kind) = npc.random_pool {
                let pool = match pool_kind {
                    RandomPoolKind::BaseRandom => &world.base_random_pool,
                    RandomPoolKind::SkelligeRandom => &world.skellige_random_pool,
                };
                let eligible: Vec<CardDefId> = pool
                    .iter()
                    .copied()
                    .filter(|&id| self.inventory.missing_copies(id, catalog) > 0)
                    .collect();
                if !eligible.is_empty() {
                    let mut rng = Mulberry32::new(self.random_pool_rng_state);
                    let idx = rng.next_usize_bound(eligible.len());
                    self.random_pool_rng_state = rng.state();
                    let chosen = eligible[idx];
                    if self.inventory.add_card(chosen, 1, catalog) > 0 {
                        awarded_cards.push(chosen);
                    }
                }
            }
        }

        Ok(NpcMatchReward {
            crowns_earned: npc.crown_reward,
            awarded_cards,
            first_time_defeat,
        })
    }

    /// Enters one of the two 4-round elimination tournaments (Passiflora or Beauclair).
    ///
    /// Enforces entry fee, forced faction (Beauclair requires `Faction::Skellige`),
    /// and strict deck validity against career inventory.
    pub fn start_tournament(
        &mut self,
        tournament_id: TournamentId,
        deck: &DeckList,
        world: &WorldCatalog,
        catalog: &CardCatalog,
    ) -> Result<(), CareerError> {
        let def = world
            .tournament(tournament_id)
            .ok_or(CareerError::UnknownTournament(tournament_id))?;

        if let Some(required) = def.forced_faction
            && deck.faction != required
        {
            return Err(CareerError::WrongTournamentFaction {
                tournament: tournament_id,
                required,
                actual: deck.faction,
            });
        }

        DeckValidator::validate(deck, catalog, Some(&self.inventory))
            .map_err(CareerError::InvalidTournamentDeck)?;

        if self.crowns < def.entry_fee {
            return Err(CareerError::InsufficientCrowns {
                needed: def.entry_fee,
                available: self.crowns,
            });
        }

        self.crowns -= def.entry_fee;
        let prog = self.tournaments.entry(tournament_id).or_default();
        prog.current_round = 0;
        prog.active = true;
        prog.attempts = prog.attempts.saturating_add(1);
        Ok(())
    }

    /// Records the result of the current round in an active tournament.
    ///
    /// Losing ANY round resets `current_round` to `0` and deactivates the run immediately.
    pub fn record_tournament_match(
        &mut self,
        tournament_id: TournamentId,
        won: bool,
        world: &WorldCatalog,
        catalog: &CardCatalog,
    ) -> Result<(TournamentRoundOutcome, Vec<CardDefId>), CareerError> {
        let def = world
            .tournament(tournament_id)
            .ok_or(CareerError::UnknownTournament(tournament_id))?;
        let round_idx = {
            let prog = self
                .tournaments
                .get(&tournament_id)
                .ok_or(CareerError::TournamentNotActive(tournament_id))?;
            if !prog.active {
                return Err(CareerError::TournamentNotActive(tournament_id));
            }
            prog.current_round
        };

        let mut awarded = Vec::new();
        if won && let Some(round_def) = def.rounds.get(usize::from(round_idx)) {
            self.defeated_npcs.insert(round_def.npc_id.clone());
            *self.npc_wins.entry(round_def.npc_id.clone()).or_insert(0) += 1;
            if let Some(card_id) = round_def.reward_card
                && self.inventory.add_card(card_id, 1, catalog) > 0
            {
                awarded.push(card_id);
            }
        } else if !won && let Some(round_def) = def.rounds.get(usize::from(round_idx)) {
            *self.npc_losses.entry(round_def.npc_id.clone()).or_insert(0) += 1;
        }

        let total_rounds = u8::try_from(def.rounds.len()).unwrap_or(4);
        let prog = self.tournaments.entry(tournament_id).or_default();
        let outcome = prog.record_round_result(won, total_rounds);
        if outcome == TournamentRoundOutcome::Champion {
            self.crowns = self.crowns.saturating_add(def.prize_crowns);
        }

        Ok((outcome, awarded))
    }
}
