import QuotaMochi.QueryLattice
import QuotaMochi.CreditPools
import QuotaMochi.SnapshotScheduler
import QuotaMochi.Lifecycle
import QuotaMochi.WidgetGeometry

/-!
# Axiom Audit Gate — Zero `sorryAx`, Zero Custom Axioms

Audits every flagship theorem across all 5 QuotaMochi formal verification modules.
Expected axioms: ONLY standard Lean 4 kernel axioms (`propext`, `Classical.choice`, `Quot.sound`)
or empty (pure constructive proofs). Any `sorryAx` or custom axiom fails the gate.
-/

-- Subsystem 1: QueryLattice
#print axioms QuotaMochi.QueryLattice.projection_invariance
#print axioms QuotaMochi.QueryLattice.conjunctive_availability_iff
#print axioms QuotaMochi.QueryLattice.hidden_exhausted_window_still_blocks
#print axioms QuotaMochi.QueryLattice.conservative_exhausted_past_reset
#print axioms QuotaMochi.QueryLattice.blocker_supremum_sound
#print axioms QuotaMochi.QueryLattice.blocker_unknown_no_fabrication
#print axioms QuotaMochi.QueryLattice.strict_fresh_monotone
#print axioms QuotaMochi.QueryLattice.decreasing_remaining_monotone
#print axioms QuotaMochi.QueryLattice.non_subscription_targets_have_empty_windows
#print axioms QuotaMochi.QueryLattice.balance_only_skips_ghost_subscription
#print axioms QuotaMochi.QueryLattice.routing_available_strictly_precedes_unavailable
#print axioms QuotaMochi.QueryLattice.sorted_available_prefix
#print axioms QuotaMochi.QueryLattice.recommended_is_available_head

-- Subsystem 2: CreditPools
#print axioms QuotaMochi.CreditPools.parseMinor_formatPlain_roundtrip
#print axioms QuotaMochi.CreditPools.half_open_boundary
#print axioms QuotaMochi.CreditPools.checkin_d1_to_d30_ramp
#print axioms QuotaMochi.CreditPools.checkin_d31_minus_1s_half_open
#print axioms QuotaMochi.CreditPools.checkin_d31_steady
#print axioms QuotaMochi.CreditPools.checkin_31_lot_staggered_overlap
#print axioms QuotaMochi.CreditPools.checkin_d31_to_d61_decay
#print axioms QuotaMochi.CreditPools.checkin_d61_zero
#print axioms QuotaMochi.CreditPools.no_total_no_pct
#print axioms QuotaMochi.CreditPools.official_remaining_preserved_and_mismatch_flagged
#print axioms QuotaMochi.CreditPools.past_expiry_forces_stale_and_unavailable
#print axioms QuotaMochi.CreditPools.cross_unit_switch_isolates_draft
#print axioms QuotaMochi.CreditPools.custom_pool_domain_safety
#print axioms QuotaMochi.CreditPools.custom_and_harness_pools_preserve_zero_fabrication

-- Subsystem 3: SnapshotScheduler
#print axioms QuotaMochi.SnapshotScheduler.applyOutcome_preserves_valid
#print axioms QuotaMochi.SnapshotScheduler.future_skew_forces_stale_regardless_of_ttl
#print axioms QuotaMochi.SnapshotScheduler.ttl_expiry_forces_stale_even_at_max_revision
#print axioms QuotaMochi.SnapshotScheduler.applyStaleness_non_healthy_none
#print axioms QuotaMochi.SnapshotScheduler.applyStaleness_idempotent
#print axioms QuotaMochi.SnapshotScheduler.event_driven_tight_stale_boundary
#print axioms QuotaMochi.SnapshotScheduler.extBackoffSecs_bounds_and_cap
#print axioms QuotaMochi.SnapshotScheduler.extBackoffSecs_monotone
#print axioms QuotaMochi.SnapshotScheduler.auth_expired_non_external_pauses
#print axioms QuotaMochi.SnapshotScheduler.auth_expired_external_backoff_bounded
#print axioms QuotaMochi.SnapshotScheduler.reset_credential_unpauses
#print axioms QuotaMochi.SnapshotScheduler.idle_scheduler_zero_wakeups
#print axioms QuotaMochi.SnapshotScheduler.metadata_edit_zero_probes
#print axioms QuotaMochi.SnapshotScheduler.metadata_edit_commutes_with_poll_step
#print axioms QuotaMochi.SnapshotScheduler.short_alias_orthogonal_to_account_alias

-- Subsystem 4: Lifecycle
#print axioms QuotaMochi.Lifecycle.silent_reader_window_safe
#print axioms QuotaMochi.Lifecycle.interactive_close_is_cancelled
#print axioms QuotaMochi.Lifecycle.demo_mode_zero_side_effects
#print axioms QuotaMochi.Lifecycle.stale_generation_event_rejected
#print axioms QuotaMochi.Lifecycle.cancel_updater_preserves_checked
#print axioms QuotaMochi.Lifecycle.cancel_invalidates_inflight_events
#print axioms QuotaMochi.Lifecycle.uninstall_stop_before_cleanup
#print axioms QuotaMochi.Lifecycle.reparse_point_aborts_before_mutation
#print axioms QuotaMochi.Lifecycle.uninstall_preserves_user_files

-- Subsystem 6: WidgetGeometry
#print axioms QuotaMochi.WidgetGeometry.widget_grid_hover_invariant
#print axioms QuotaMochi.WidgetGeometry.widget_grid_vertical_bounds
#print axioms QuotaMochi.WidgetGeometry.widget_grid_whole_row_viewport
#print axioms QuotaMochi.WidgetGeometry.credit_footer_hover_invariant
#print axioms QuotaMochi.WidgetGeometry.credit_footer_non_chasm_bound
#print axioms QuotaMochi.WidgetGeometry.credit_footer_exact_hug_when_tall
#print axioms QuotaMochi.WidgetGeometry.ball_visual_semantic_unity
#print axioms QuotaMochi.WidgetGeometry.ball_zero_percent_zero_arc
#print axioms QuotaMochi.WidgetGeometry.ball_full_percent_full_arc
#print axioms QuotaMochi.WidgetGeometry.ball_arc_monotone
#print axioms QuotaMochi.WidgetGeometry.spring_energy_strict_contraction
#print axioms QuotaMochi.WidgetGeometry.spring_settled_absorbing_zero_wakeups
#print axioms QuotaMochi.WidgetGeometry.spring_terminates_finite_steps
#print axioms QuotaMochi.WidgetGeometry.spring_interruptible_preserves_velocity
