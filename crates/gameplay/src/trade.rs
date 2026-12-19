//! Standalone Atomic Trade Gameplay Plugin.
//!
//! Provides two-player trade sessions with offer staging, lock-step confirmation,
//! distance-based abortion hooks, and atomic disjoint inventory swaps with full rollback.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use shardspan_core::{DomainEvent, EntityStore, GameplayPlugin, Guid, PluginContext};

use crate::inventory::{InventoryComponent, ItemStack};

/// Offer submitted by a player in a trade session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TradeOffer {
    pub items: Vec<ItemStack>,
    pub currency: u64,
}

/// Active trade session between two entities.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeSession {
    pub session_id: u64,
    pub player_a: Guid,
    pub player_b: Guid,
    pub offer_a: TradeOffer,
    pub offer_b: TradeOffer,
    pub locked_a: bool,
    pub locked_b: bool,
    pub accepted_a: bool,
    pub accepted_b: bool,
    pub completed: bool,
}

impl TradeSession {
    pub fn new(session_id: u64, player_a: Guid, player_b: Guid) -> Self {
        Self {
            session_id,
            player_a,
            player_b,
            offer_a: TradeOffer::default(),
            offer_b: TradeOffer::default(),
            locked_a: false,
            locked_b: false,
            accepted_a: false,
            accepted_b: false,
            completed: false,
        }
    }

    /// Sets the offer for the given participant, unlocking the session if previously locked.
    pub fn set_offer(&mut self, player: Guid, offer: TradeOffer) -> Result<(), &'static str> {
        if self.completed {
            return Err("Trade session already finished");
        }
        if player == self.player_a {
            self.offer_a = offer;
        } else if player == self.player_b {
            self.offer_b = offer;
        } else {
            return Err("Player not a participant in trade");
        }
        self.locked_a = false;
        self.locked_b = false;
        self.accepted_a = false;
        self.accepted_b = false;
        Ok(())
    }

    /// Locks in the offer. Both players must lock before accepting.
    pub fn lock(&mut self, player: Guid) -> Result<(), &'static str> {
        if self.completed {
            return Err("Trade session already finished");
        }
        if player == self.player_a {
            self.locked_a = true;
            Ok(())
        } else if player == self.player_b {
            self.locked_b = true;
            Ok(())
        } else {
            Err("Player not a participant in trade")
        }
    }

    /// Marks acceptance. Only valid once both participants have locked their offers.
    pub fn accept(&mut self, player: Guid) -> Result<bool, &'static str> {
        if self.completed {
            return Err("Trade session already finished");
        }
        if !self.locked_a || !self.locked_b {
            return Err("Both players must lock their offers before accepting");
        }

        if player == self.player_a {
            self.accepted_a = true;
        } else if player == self.player_b {
            self.accepted_b = true;
        } else {
            return Err("Player not a participant in trade");
        }

        Ok(self.accepted_a && self.accepted_b)
    }
}

/// Domain event emitted upon successful atomic trade completion.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeCompletedEvent {
    pub session_id: u64,
    pub player_a: Guid,
    pub player_b: Guid,
}

impl DomainEvent for TradeCompletedEvent {}

/// Manages active trade sessions across players.
#[derive(Default)]
pub struct TradeManager {
    sessions: HashMap<u64, TradeSession>,
    player_to_session: HashMap<Guid, u64>,
    next_session_id: u64,
}

#[inline]
pub(crate) fn distance_3d(p1: (f32, f32, f32), p2: (f32, f32, f32)) -> f32 {
    let dx = p1.0 - p2.0;
    let dy = p1.1 - p2.1;
    let dz = p1.2 - p2.2;
    (dx * dx + dy * dy + dz * dz).sqrt()
}

impl TradeManager {
    pub const MAX_TRADE_DISTANCE: f32 = 5.0;

    pub fn new() -> Self {
        Self {
            sessions: HashMap::new(),
            player_to_session: HashMap::new(),
            next_session_id: 1,
        }
    }

    /// Initiates a new trade session between two entities within distance limit.
    pub fn start_session(
        &mut self,
        p1: Guid,
        p2: Guid,
        entities: &EntityStore,
    ) -> Result<u64, &'static str> {
        if p1 == p2 {
            return Err("Cannot trade with self");
        }
        if self.player_to_session.contains_key(&p1) || self.player_to_session.contains_key(&p2) {
            return Err("Player already in active trade session");
        }

        let e1 = entities.get_by_guid(p1).ok_or("Player 1 not found")?;
        let e2 = entities.get_by_guid(p2).ok_or("Player 2 not found")?;

        let dist = distance_3d(e1.position, e2.position);

        if dist > Self::MAX_TRADE_DISTANCE {
            return Err("Players too far apart to initiate trade");
        }

        let session_id = self.next_session_id;
        self.next_session_id += 1;

        let session = TradeSession::new(session_id, p1, p2);
        self.sessions.insert(session_id, session);
        self.player_to_session.insert(p1, session_id);
        self.player_to_session.insert(p2, session_id);

        Ok(session_id)
    }

    pub fn get_session(&self, session_id: u64) -> Option<&TradeSession> {
        self.sessions.get(&session_id)
    }

    pub fn get_session_mut(&mut self, session_id: u64) -> Option<&mut TradeSession> {
        self.sessions.get_mut(&session_id)
    }

    pub fn get_session_by_player(&self, player: Guid) -> Option<&TradeSession> {
        let session_id = self.player_to_session.get(&player)?;
        self.sessions.get(session_id)
    }

    pub fn is_player_trading(&self, player: Guid) -> bool {
        self.player_to_session.contains_key(&player)
    }

    pub fn cancel_session(
        &mut self,
        session_id: u64,
        actor_guid: Guid,
    ) -> Result<TradeSession, &'static str> {
        let session = self
            .sessions
            .get(&session_id)
            .ok_or("Trade session not found")?;
        if session.player_a != actor_guid && session.player_b != actor_guid {
            return Err("Caller is not a participant in this trade session");
        }
        let session = self.sessions.remove(&session_id).unwrap();
        self.player_to_session.remove(&session.player_a);
        self.player_to_session.remove(&session.player_b);
        Ok(session)
    }

    /// Aborts active session if a participant moves beyond maximum allowed distance.
    pub fn check_distance_and_abort(
        &mut self,
        moved_guid: Guid,
        entities: &EntityStore,
    ) -> Option<u64> {
        let session_id = *self.player_to_session.get(&moved_guid)?;
        let session = self.sessions.get(&session_id)?;

        let e1 = entities.get_by_guid(session.player_a)?;
        let e2 = entities.get_by_guid(session.player_b)?;

        let dist = distance_3d(e1.position, e2.position);

        if dist > Self::MAX_TRADE_DISTANCE {
            let _ = self.cancel_session(session_id, moved_guid);
            Some(session_id)
        } else {
            None
        }
    }

    /// Executes atomic item swap between both participants using disjoint mutable borrows.
    pub fn execute_atomic_swap(
        &mut self,
        session_id: u64,
        entities: &mut EntityStore,
    ) -> Result<TradeCompletedEvent, &'static str> {
        let (p1, p2) = {
            let session = self
                .sessions
                .get(&session_id)
                .ok_or("Trade session not found")?;

            if !session.accepted_a || !session.accepted_b {
                return Err("Trade not accepted by both participants");
            }
            (session.player_a, session.player_b)
        };

        // Disjoint mutable borrow of both player entities simultaneously
        let (e1, e2) = entities
            .get_two_mut(p1, p2)
            .ok_or("Entities could not be disjointly borrowed")?;

        // Re-verify distance at commit time
        let dist = distance_3d(e1.position, e2.position);
        if dist > Self::MAX_TRADE_DISTANCE {
            let _ = self.cancel_session(session_id, p1);
            return Err("Players moved too far apart to complete trade");
        }

        let session = self
            .sessions
            .get_mut(&session_id)
            .ok_or("Trade session not found")?;

        let inv1 = match e1.get_component_mut::<InventoryComponent>() {
            Some(inv) => inv,
            None => {
                session.accepted_a = false;
                session.accepted_b = false;
                session.locked_a = false;
                session.locked_b = false;
                return Err("Player 1 has no inventory");
            }
        };
        let inv2 = match e2.get_component_mut::<InventoryComponent>() {
            Some(inv) => inv,
            None => {
                session.accepted_a = false;
                session.accepted_b = false;
                session.locked_a = false;
                session.locked_b = false;
                return Err("Player 2 has no inventory");
            }
        };

        // Validate staging inventories with bilateral lock reset on validation failure
        let validation_res: Result<(InventoryComponent, InventoryComponent), &'static str> =
            (|| {
                // 1. Verify currency balances
                if inv1.currency < session.offer_a.currency {
                    return Err("Player A has insufficient currency");
                }
                if inv2.currency < session.offer_b.currency {
                    return Err("Player B has insufficient currency");
                }

                // 2. Verify item ownership and remove offered items on cloned staging inventories
                let mut test_inv1 = inv1.clone();
                let mut test_inv2 = inv2.clone();

                for item in &session.offer_a.items {
                    if !test_inv1.remove_item_stack(item) {
                        return Err("Player A no longer possesses offered item");
                    }
                }
                for item in &session.offer_b.items {
                    if !test_inv2.remove_item_stack(item) {
                        return Err("Player B no longer possesses offered item");
                    }
                }

                // 3. Verify weight limits
                let weight_a_to_b: f32 =
                    session.offer_a.items.iter().map(|i| i.total_weight()).sum();
                let weight_b_to_a: f32 =
                    session.offer_b.items.iter().map(|i| i.total_weight()).sum();

                if test_inv1.current_weight() + weight_b_to_a > test_inv1.max_weight {
                    return Err("Player A would exceed max weight");
                }
                if test_inv2.current_weight() + weight_a_to_b > test_inv2.max_weight {
                    return Err("Player B would exceed max weight");
                }

                // 4. Verify slot capacities and add incoming items
                for item in &session.offer_b.items {
                    if test_inv1.add_item(item.clone()).is_err() {
                        return Err("Player A has insufficient inventory slots for trade");
                    }
                }
                for item in &session.offer_a.items {
                    if test_inv2.add_item(item.clone()).is_err() {
                        return Err("Player B has insufficient inventory slots for trade");
                    }
                }

                // 5. Settle currency
                test_inv1.currency = test_inv1
                    .currency
                    .checked_sub(session.offer_a.currency)
                    .and_then(|c| c.checked_add(session.offer_b.currency))
                    .ok_or("Currency overflow")?;
                test_inv2.currency = test_inv2
                    .currency
                    .checked_sub(session.offer_b.currency)
                    .and_then(|c| c.checked_add(session.offer_a.currency))
                    .ok_or("Currency overflow")?;

                Ok((test_inv1, test_inv2))
            })();

        let (test_inv1, test_inv2) = match validation_res {
            Ok(invs) => invs,
            Err(err) => {
                session.accepted_a = false;
                session.accepted_b = false;
                session.locked_a = false;
                session.locked_b = false;
                return Err(err);
            }
        };

        // 6. Commit verified state back to entity components
        *inv1 = test_inv1;
        *inv2 = test_inv2;

        session.completed = true;
        let completed_event = TradeCompletedEvent {
            session_id,
            player_a: p1,
            player_b: p2,
        };

        // Clean up session mappings
        let _ = self.cancel_session(session_id, p1);

        Ok(completed_event)
    }
}

/// Standalone plugin for atomic two-player trade transactions.
pub struct TradePlugin;

impl GameplayPlugin for TradePlugin {
    fn id(&self) -> &'static str {
        "trade"
    }

    fn build(&self, _ctx: &mut PluginContext) {
        // Trade management is registered and accessible via node runtime
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shardspan_core::EntityType;

    #[test]
    fn test_atomic_trade_lifecycle_and_swap() {
        let mut store = EntityStore::new();
        let p1 = Guid::new(EntityType::Player, 1, 100);
        let p2 = Guid::new(EntityType::Player, 1, 200);

        let k1 = store.spawn(p1, (0.0, 0.0, 0.0));
        let k2 = store.spawn(p2, (2.0, 0.0, 0.0)); // 2m distance (< 5m)

        // Give both players inventories
        let mut inv1 = InventoryComponent::new(4, 100.0).with_currency(100);
        let sword = ItemStack::new(10, "Excalibur", 1, 10.0);
        inv1.add_item(sword.clone()).unwrap();
        store.get_mut(k1).unwrap().add_component(inv1);

        let mut inv2 = InventoryComponent::new(4, 100.0).with_currency(0);
        let shield = ItemStack::new(20, "Aegis Shield", 1, 12.0);
        inv2.add_item(shield.clone()).unwrap();
        store.get_mut(k2).unwrap().add_component(inv2);

        let mut trade_mgr = TradeManager::new();
        let session_id = trade_mgr.start_session(p1, p2, &store).unwrap();

        // Staging offers
        let offer_a = TradeOffer {
            items: vec![sword.clone()],
            currency: 50,
        };
        let offer_b = TradeOffer {
            items: vec![shield.clone()],
            currency: 0,
        };

        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .set_offer(p1, offer_a)
            .unwrap();
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .set_offer(p2, offer_b)
            .unwrap();

        // Lock step
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .lock(p1)
            .unwrap();
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .lock(p2)
            .unwrap();

        // Acceptance
        assert!(!trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .accept(p1)
            .unwrap());
        assert!(trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .accept(p2)
            .unwrap());

        // Execute atomic swap using disjoint mutable borrows
        let result = trade_mgr.execute_atomic_swap(session_id, &mut store);
        assert!(result.is_ok());

        let p1_inv = store
            .get(k1)
            .unwrap()
            .get_component::<InventoryComponent>()
            .unwrap();
        let p2_inv = store
            .get(k2)
            .unwrap()
            .get_component::<InventoryComponent>()
            .unwrap();

        // Verify Player 1 now has shield and Player 2 has sword (no duplication)
        assert_eq!(p1_inv.slots[0], Some(shield));
        assert_eq!(p1_inv.slots[1], None);
        assert_eq!(p1_inv.currency, 50);

        assert_eq!(p2_inv.slots[0], Some(sword));
        assert_eq!(p2_inv.slots[1], None);
        assert_eq!(p2_inv.currency, 50);
    }

    #[test]
    fn test_trade_fails_when_offered_item_missing() {
        let mut store = EntityStore::new();
        let p1 = Guid::new(EntityType::Player, 1, 100);
        let p2 = Guid::new(EntityType::Player, 1, 200);

        let k1 = store.spawn(p1, (0.0, 0.0, 0.0));
        let k2 = store.spawn(p2, (2.0, 0.0, 0.0));

        let inv1 = InventoryComponent::new(4, 100.0);
        store.get_mut(k1).unwrap().add_component(inv1);

        let mut inv2 = InventoryComponent::new(4, 100.0);
        let shield = ItemStack::new(20, "Shield", 1, 5.0);
        inv2.add_item(shield.clone()).unwrap();
        store.get_mut(k2).unwrap().add_component(inv2);

        let mut trade_mgr = TradeManager::new();
        let session_id = trade_mgr.start_session(p1, p2, &store).unwrap();

        // Player A offers a sword they do not have
        let phantom_sword = ItemStack::new(10, "Ghost Sword", 1, 5.0);
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .set_offer(
                p1,
                TradeOffer {
                    items: vec![phantom_sword],
                    currency: 0,
                },
            )
            .unwrap();
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .set_offer(
                p2,
                TradeOffer {
                    items: vec![shield],
                    currency: 0,
                },
            )
            .unwrap();

        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .lock(p1)
            .unwrap();
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .lock(p2)
            .unwrap();
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .accept(p1)
            .unwrap();
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .accept(p2)
            .unwrap();

        let res = trade_mgr.execute_atomic_swap(session_id, &mut store);
        assert_eq!(res, Err("Player A no longer possesses offered item"));
    }

    #[test]
    fn test_trade_fails_when_insufficient_currency() {
        let mut store = EntityStore::new();
        let p1 = Guid::new(EntityType::Player, 1, 100);
        let p2 = Guid::new(EntityType::Player, 1, 200);

        let k1 = store.spawn(p1, (0.0, 0.0, 0.0));
        let k2 = store.spawn(p2, (2.0, 0.0, 0.0));

        let inv1 = InventoryComponent::new(4, 100.0).with_currency(10);
        store.get_mut(k1).unwrap().add_component(inv1);

        let inv2 = InventoryComponent::new(4, 100.0).with_currency(100);
        store.get_mut(k2).unwrap().add_component(inv2);

        let mut trade_mgr = TradeManager::new();
        let session_id = trade_mgr.start_session(p1, p2, &store).unwrap();

        // Player A offers 50 currency but only has 10
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .set_offer(
                p1,
                TradeOffer {
                    items: vec![],
                    currency: 50,
                },
            )
            .unwrap();
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .set_offer(
                p2,
                TradeOffer {
                    items: vec![],
                    currency: 10,
                },
            )
            .unwrap();

        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .lock(p1)
            .unwrap();
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .lock(p2)
            .unwrap();
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .accept(p1)
            .unwrap();
        trade_mgr
            .get_session_mut(session_id)
            .unwrap()
            .accept(p2)
            .unwrap();

        let res = trade_mgr.execute_atomic_swap(session_id, &mut store);
        assert_eq!(res, Err("Player A has insufficient currency"));
    }

    #[test]
    fn test_distance_check_aborts_trade() {
        let mut store = EntityStore::new();
        let p1 = Guid::new(EntityType::Player, 1, 300);
        let p2 = Guid::new(EntityType::Player, 1, 400);

        let _k1 = store.spawn(p1, (0.0, 0.0, 0.0));
        let k2 = store.spawn(p2, (3.0, 0.0, 0.0));

        let mut trade_mgr = TradeManager::new();
        let session_id = trade_mgr.start_session(p1, p2, &store).unwrap();

        // Player 2 walks away to 10m
        store.get_mut(k2).unwrap().position.0 = 10.0;

        let aborted = trade_mgr.check_distance_and_abort(p2, &store);
        assert_eq!(aborted, Some(session_id));
        assert!(trade_mgr.get_session_mut(session_id).is_none());
    }

    #[test]
    fn test_mutation_killing_boundary_trade_coverage() {
        let mut store = EntityStore::new();
        let p1 = Guid::new(EntityType::Player, 1, 501);
        let p2 = Guid::new(EntityType::Player, 1, 502);
        let p3 = Guid::new(EntityType::Player, 1, 503);
        let outsider = Guid::new(EntityType::Player, 1, 999);

        // Spawn entities
        let _k1 = store.spawn(p1, (0.0, 0.0, 0.0));
        let k2 = store.spawn(p2, (3.0, 4.0, 0.0)); // Exact distance = 5.0 (MAX_TRADE_DISTANCE)
        let _k3 = store.spawn(p3, (0.0, 0.0, 5.01)); // Distance > 5.0

        let mut trade_mgr = TradeManager::new();

        // Self trade
        assert_eq!(
            trade_mgr.start_session(p1, p1, &store),
            Err("Cannot trade with self")
        );

        // Out-of-range start
        assert_eq!(
            trade_mgr.start_session(p1, p3, &store),
            Err("Players too far apart to initiate trade")
        );

        // Exact 5.0 distance start passes and allocates sequential IDs
        let s1 = trade_mgr.start_session(p1, p2, &store).unwrap();
        assert_eq!(s1, 1);

        // Participant already in trade (p1 in trade, p3 not)
        assert_eq!(
            trade_mgr.start_session(p1, p3, &store),
            Err("Player already in active trade session")
        );
        // Participant already in trade (p3 not in trade, p2 in trade)
        assert_eq!(
            trade_mgr.start_session(p3, p2, &store),
            Err("Player already in active trade session")
        );

        // TradeSession method checks with outsider & lock states
        let session = trade_mgr.get_session_mut(s1).unwrap();
        assert_eq!(
            session.set_offer(outsider, TradeOffer::default()),
            Err("Player not a participant in trade")
        );
        assert_eq!(
            session.lock(outsider),
            Err("Player not a participant in trade")
        );
        assert_eq!(
            session.accept(outsider),
            Err("Both players must lock their offers before accepting")
        );

        // Only p1 locks -> accept must fail
        session.lock(p1).unwrap();
        assert_eq!(
            session.accept(p1),
            Err("Both players must lock their offers before accepting")
        );

        // Unlock p1 by setting offer, then only p2 locks -> accept must fail
        session.set_offer(p1, TradeOffer::default()).unwrap();
        session.lock(p2).unwrap();
        assert_eq!(
            session.accept(p2),
            Err("Both players must lock their offers before accepting")
        );

        // Both lock -> accept succeeds
        session.lock(p1).unwrap();
        assert_eq!(
            session.accept(outsider),
            Err("Player not a participant in trade")
        );
        assert!(!session.accept(p1).unwrap());
        assert!(session.accept(p2).unwrap());

        // Once completed, set_offer, lock, and accept fail
        session.completed = true;
        assert_eq!(
            session.set_offer(p1, TradeOffer::default()),
            Err("Trade session already finished")
        );
        assert_eq!(session.lock(p1), Err("Trade session already finished"));
        assert_eq!(session.accept(p1), Err("Trade session already finished"));
        session.completed = false;

        // Verify bilateral lock reset on set_offer
        session.lock(p1).unwrap();
        session.lock(p2).unwrap();
        assert!(session.locked_a && session.locked_b);
        session.set_offer(p1, TradeOffer::default()).unwrap();
        assert!(!session.locked_a);
        assert!(!session.locked_b);

        // check_distance_and_abort boundary checks
        // At exact distance 5.0 (3, 4, 0), abort should NOT trigger
        assert_eq!(trade_mgr.check_distance_and_abort(p2, &store), None);
        assert!(trade_mgr.get_session_mut(s1).is_some());

        // Move p2 to (0, 0, 5.01) -> dist > 5.0 -> abort triggers
        store.get_mut(k2).unwrap().position = (0.0, 0.0, 5.01);
        assert_eq!(trade_mgr.check_distance_and_abort(p2, &store), Some(s1));
        assert!(trade_mgr.get_session_mut(s1).is_none());
        assert_eq!(trade_mgr.check_distance_and_abort(p2, &store), None);

        // Cancel session non-existent
        assert_eq!(
            trade_mgr.cancel_session(999, p1),
            Err("Trade session not found")
        );

        // Allocate second session to check increment
        store.get_mut(k2).unwrap().position = (0.0, 0.0, 0.0);
        let s2 = trade_mgr.start_session(p1, p2, &store).unwrap();
        assert_eq!(s2, 2);
        let outsider = Guid::new(EntityType::Player, 1, 999);
        assert_eq!(
            trade_mgr.cancel_session(s2, outsider),
            Err("Caller is not a participant in this trade session")
        );
        assert!(trade_mgr.cancel_session(s2, p1).is_ok());
    }

    #[test]
    fn test_execute_atomic_swap_distance_reverification_aborts() {
        let mut store = EntityStore::new();
        let p1 = Guid::new(EntityType::Player, 1, 101);
        let p2 = Guid::new(EntityType::Player, 1, 102);

        let k1 = store.spawn(p1, (0.0, 0.0, 0.0));
        let k2 = store.spawn(p2, (2.0, 0.0, 0.0)); // initially within 5m

        let inv1 = InventoryComponent::new(4, 100.0).with_currency(50);
        let inv2 = InventoryComponent::new(4, 100.0).with_currency(50);
        store.get_mut(k1).unwrap().add_component(inv1);
        store.get_mut(k2).unwrap().add_component(inv2);

        let mut trade_mgr = TradeManager::new();
        let session_id = trade_mgr.start_session(p1, p2, &store).unwrap();

        let session = trade_mgr.get_session_mut(session_id).unwrap();
        session.lock(p1).unwrap();
        session.lock(p2).unwrap();
        session.accept(p1).unwrap();
        session.accept(p2).unwrap();

        // Player 2 walks away to 10.0m before swap executes
        store.get_mut(k2).unwrap().position = (10.0, 0.0, 0.0);

        let res = trade_mgr.execute_atomic_swap(session_id, &mut store);
        assert_eq!(res, Err("Players moved too far apart to complete trade"));
        // Session should be canceled
        assert!(trade_mgr.get_session(session_id).is_none());
    }

    #[test]
    fn test_distance_3d_exhaustive_components() {
        // dx = 12 - 10 = 2, dy = 23 - 20 = 3, dz = 36 - 30 = 6
        // sqrt(4 + 9 + 36) = sqrt(49) = 7.0
        let p1 = (10.0, 20.0, 30.0);
        let p2 = (12.0, 23.0, 36.0);
        let d = distance_3d(p1, p2);
        assert!((d - 7.0).abs() < 1e-4);
    }

    #[test]
    fn test_trade_manager_is_player_trading_and_plugin_id() {
        assert_eq!(TradePlugin.id(), "trade");

        let mut store = EntityStore::new();
        let p1 = Guid::new(EntityType::Player, 1, 301);
        let p2 = Guid::new(EntityType::Player, 1, 302);
        store.spawn(p1, (0.0, 0.0, 0.0));
        store.spawn(p2, (1.0, 0.0, 0.0));

        let mut trade_mgr = TradeManager::new();
        assert!(!trade_mgr.is_player_trading(p1));
        assert!(!trade_mgr.is_player_trading(p2));

        let sid = trade_mgr.start_session(p1, p2, &store).unwrap();
        assert!(trade_mgr.is_player_trading(p1));
        assert!(trade_mgr.is_player_trading(p2));

        trade_mgr.cancel_session(sid, p1).unwrap();
        assert!(!trade_mgr.is_player_trading(p1));
        assert!(!trade_mgr.is_player_trading(p2));
    }

    #[test]
    fn test_execute_atomic_swap_weight_limit_boundaries() {
        let mut store = EntityStore::new();
        let p1 = Guid::new(EntityType::Player, 1, 401);
        let p2 = Guid::new(EntityType::Player, 1, 402);

        // Player 1 at (0, 0, 0), Player 2 exactly at MAX_TRADE_DISTANCE (5.0, 0, 0)
        let k1 = store.spawn(p1, (0.0, 0.0, 0.0));
        let k2 = store.spawn(p2, (5.0, 0.0, 0.0));

        // Player 1 has max_weight = 10.0, initial item weight = 3.0
        // Player 2 has max_weight = 10.0, initial item weight = 4.0
        let mut inv1 = InventoryComponent::new(4, 10.0);
        let p1_base = ItemStack::new(99, "P1 Base", 1, 3.0);
        let p1_trade = ItemStack::new(101, "P1 Offered", 1, 6.0);
        inv1.add_item(p1_base).unwrap();
        inv1.add_item(p1_trade.clone()).unwrap();

        let mut inv2 = InventoryComponent::new(4, 10.0);
        let p2_base = ItemStack::new(98, "P2 Base", 1, 4.0);
        let p2_trade = ItemStack::new(102, "P2 Offered", 1, 7.0);
        inv2.add_item(p2_base).unwrap();
        inv2.add_item(p2_trade.clone()).unwrap();

        store.get_mut(k1).unwrap().add_component(inv1);
        store.get_mut(k2).unwrap().add_component(inv2);

        let mut trade_mgr = TradeManager::new();
        let sid = trade_mgr.start_session(p1, p2, &store).unwrap();

        // Player 1 offers 6.0 item; Player 2 offers 7.0 item.
        // After trade:
        // Player 1 weight: (3.0 + 6.0 - 6.0) + 7.0 = 3.0 + 7.0 = 10.0 == max_weight (exact boundary)
        // Player 2 weight: (4.0 + 7.0 - 7.0) + 6.0 = 4.0 + 6.0 = 10.0 == max_weight (exact boundary)
        let session = trade_mgr.get_session_mut(sid).unwrap();
        session
            .set_offer(
                p1,
                TradeOffer {
                    items: vec![p1_trade],
                    currency: 0,
                },
            )
            .unwrap();
        session
            .set_offer(
                p2,
                TradeOffer {
                    items: vec![p2_trade],
                    currency: 0,
                },
            )
            .unwrap();
        session.lock(p1).unwrap();
        session.lock(p2).unwrap();

        // Test bilateral acceptance requirement: only one accepted must fail
        session.accepted_a = true;
        session.accepted_b = false;
        assert_eq!(
            trade_mgr.execute_atomic_swap(sid, &mut store),
            Err("Trade not accepted by both participants")
        );
        let session = trade_mgr.get_session_mut(sid).unwrap();
        session.accepted_a = false;
        session.accepted_b = true;
        assert_eq!(
            trade_mgr.execute_atomic_swap(sid, &mut store),
            Err("Trade not accepted by both participants")
        );

        // Both accepted: exact max trade distance and exact max weight for both players MUST succeed
        let session = trade_mgr.get_session_mut(sid).unwrap();
        session.accepted_a = true;
        session.accepted_b = true;
        assert!(trade_mgr.execute_atomic_swap(sid, &mut store).is_ok());

        // Now test Player A exceeding weight: Player A has 3.0 base, receives 7.1 -> 10.1 > 10.0
        let sid2 = trade_mgr.start_session(p1, p2, &store).unwrap();
        let item_overweight_a = ItemStack::new(103, "Overweight For A", 1, 7.1);
        store
            .get_mut(k2)
            .unwrap()
            .get_component_mut::<InventoryComponent>()
            .unwrap()
            .add_item(item_overweight_a.clone())
            .unwrap();

        let session2 = trade_mgr.get_session_mut(sid2).unwrap();
        session2
            .set_offer(
                p2,
                TradeOffer {
                    items: vec![item_overweight_a],
                    currency: 0,
                },
            )
            .unwrap();
        session2.lock(p1).unwrap();
        session2.lock(p2).unwrap();
        session2.accept(p1).unwrap();
        session2.accept(p2).unwrap();

        assert_eq!(
            trade_mgr.execute_atomic_swap(sid2, &mut store),
            Err("Player A would exceed max weight")
        );
        trade_mgr.cancel_session(sid2, p1).unwrap();

        // Now test Player B exceeding weight: Player B has 4.0 base, receives 6.1 -> 10.1 > 10.0
        let sid3 = trade_mgr.start_session(p1, p2, &store).unwrap();
        let item_overweight_b = ItemStack::new(104, "Overweight For B", 1, 6.1);
        store
            .get_mut(k1)
            .unwrap()
            .get_component_mut::<InventoryComponent>()
            .unwrap()
            .add_item(item_overweight_b.clone())
            .unwrap();

        let session3 = trade_mgr.get_session_mut(sid3).unwrap();
        session3
            .set_offer(
                p1,
                TradeOffer {
                    items: vec![item_overweight_b],
                    currency: 0,
                },
            )
            .unwrap();
        session3.lock(p1).unwrap();
        session3.lock(p2).unwrap();
        session3.accept(p1).unwrap();
        session3.accept(p2).unwrap();

        assert_eq!(
            trade_mgr.execute_atomic_swap(sid3, &mut store),
            Err("Player B would exceed max weight")
        );
        trade_mgr.cancel_session(sid3, p1).unwrap();

        // Test distance boundary > MAX_TRADE_DISTANCE (5.001) at session start
        store.get_mut(k2).unwrap().position = (5.001, 0.0, 0.0);
        let sid4 = trade_mgr.start_session(p1, p2, &store);
        assert!(sid4.is_err()); // start_session rejects > 5.0
    }

    #[test]
    fn test_execute_atomic_swap_commit_distance_boundary() {
        let mut store = EntityStore::new();
        let p1 = Guid::new(EntityType::Player, 1, 501);
        let p2 = Guid::new(EntityType::Player, 1, 502);

        let k1 = store.spawn(p1, (0.0, 0.0, 0.0));
        let k2 = store.spawn(p2, (1.0, 0.0, 0.0));

        let inv1 = InventoryComponent::new(4, 100.0);
        let inv2 = InventoryComponent::new(4, 100.0);
        store.get_mut(k1).unwrap().add_component(inv1);
        store.get_mut(k2).unwrap().add_component(inv2);

        let mut trade_mgr = TradeManager::new();

        // Start within range (1.0m), lock & accept, then move Player 2 to exactly 5.0m (MAX_TRADE_DISTANCE)
        let sid1 = trade_mgr.start_session(p1, p2, &store).unwrap();
        let sess1 = trade_mgr.get_session_mut(sid1).unwrap();
        sess1.lock(p1).unwrap();
        sess1.lock(p2).unwrap();
        sess1.accept(p1).unwrap();
        sess1.accept(p2).unwrap();

        store.get_mut(k2).unwrap().position = (5.0, 0.0, 0.0);
        assert!(trade_mgr.execute_atomic_swap(sid1, &mut store).is_ok());

        // Move Player 2 beyond MAX_TRADE_DISTANCE (5.001m) at commit time -> must fail
        store.get_mut(k2).unwrap().position = (1.0, 0.0, 0.0);
        let sid2 = trade_mgr.start_session(p1, p2, &store).unwrap();
        let sess2 = trade_mgr.get_session_mut(sid2).unwrap();
        sess2.lock(p1).unwrap();
        sess2.lock(p2).unwrap();
        sess2.accept(p1).unwrap();
        sess2.accept(p2).unwrap();

        store.get_mut(k2).unwrap().position = (5.001, 0.0, 0.0);
        assert_eq!(
            trade_mgr.execute_atomic_swap(sid2, &mut store),
            Err("Players moved too far apart to complete trade")
        );
    }

    #[test]
    fn test_execute_atomic_swap_validation_failure_resets_bilateral_locks() {
        let mut store = EntityStore::new();
        let p1 = Guid::new(EntityType::Player, 1, 601);
        let p2 = Guid::new(EntityType::Player, 1, 602);

        let k1 = store.spawn(p1, (0.0, 0.0, 0.0));
        let k2 = store.spawn(p2, (1.0, 0.0, 0.0));

        // Player 1 has full inventory (capacity 1, 1 item)
        let mut inv1 = InventoryComponent::new(1, 100.0);
        inv1.add_item(ItemStack::new(1, "Ore", 1, 1.0)).unwrap();

        // Player 2 has 2 items
        let mut inv2 = InventoryComponent::new(2, 100.0);
        let item_a = ItemStack::new(10, "Gem", 1, 1.0);
        let item_b = ItemStack::new(11, "Ruby", 1, 1.0);
        inv2.add_item(item_a.clone()).unwrap();
        inv2.add_item(item_b.clone()).unwrap();

        store.get_mut(k1).unwrap().add_component(inv1);
        store.get_mut(k2).unwrap().add_component(inv2);

        let mut trade_mgr = TradeManager::new();
        let sid = trade_mgr.start_session(p1, p2, &store).unwrap();

        // Player 2 offers 2 items, but Player 1 has only 1 slot and offers 0 items (insufficient slots)
        let session = trade_mgr.get_session_mut(sid).unwrap();
        session
            .set_offer(
                p2,
                TradeOffer {
                    items: vec![item_a, item_b],
                    currency: 0,
                },
            )
            .unwrap();
        session.lock(p1).unwrap();
        session.lock(p2).unwrap();
        session.accept(p1).unwrap();
        session.accept(p2).unwrap();

        assert!(session.locked_a && session.locked_b);
        assert!(session.accepted_a && session.accepted_b);

        // Validation failure due to insufficient slots
        let err = trade_mgr.execute_atomic_swap(sid, &mut store);
        assert_eq!(
            err,
            Err("Player A has insufficient inventory slots for trade")
        );

        // Both players' acceptance AND locks MUST be reset to false
        let session = trade_mgr.get_session(sid).unwrap();
        assert!(!session.accepted_a, "Player A acceptance should be reset");
        assert!(!session.accepted_b, "Player B acceptance should be reset");
        assert!(!session.locked_a, "Player A lock should be reset");
        assert!(!session.locked_b, "Player B lock should be reset");

        // Now test pre-validation missing inventory component resets locks
        trade_mgr.cancel_session(sid, p1).unwrap();
        let sid2 = trade_mgr.start_session(p1, p2, &store).unwrap();
        let session2 = trade_mgr.get_session_mut(sid2).unwrap();
        session2.lock(p1).unwrap();
        session2.lock(p2).unwrap();
        session2.accept(p1).unwrap();
        session2.accept(p2).unwrap();

        // Remove Player 1's inventory component
        store
            .get_mut(k1)
            .unwrap()
            .components
            .remove_component::<InventoryComponent>();

        let err2 = trade_mgr.execute_atomic_swap(sid2, &mut store);
        assert_eq!(err2, Err("Player 1 has no inventory"));

        let session2 = trade_mgr.get_session(sid2).unwrap();
        assert!(!session2.accepted_a);
        assert!(!session2.accepted_b);
        assert!(!session2.locked_a);
        assert!(!session2.locked_b);
    }
}
