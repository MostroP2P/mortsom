# Acceptance ledger

One row per scenario and platform. A cell is **accepted** only after a live run through the real app v2 UI
proves the assertions in [spec.md](../spec.md) section 2 and finishes verified cleanup. Builds, unit tests,
onboarding, identity probes, cancellation diagnostics and skipped cases never count.

**Connected wallet (NWC) family, first live run 2026-12-03 on Linux** (spec 8.9):
- **Setup:**
  - App `main` at `0293bd44`, connected to one in-stack NWC service per actor (`mortsom-nwc-bridge`) backed by that actor's LND node.
  - mostrod image `git-d9b2ed7`, bond off (daemon `4c2fdda3…`).
  - Mortsom at this change.
- **Result: 2 passed, 3 failed, 2 not run.** Every failure and both skips are on the app:
  - The wallet pay screen's `pay.invoice.text`, and the wallet's `invoice.nwc.text`, sit on a zero-size node that no accessibility tree carries (MostroP2P/app#953). The run cannot authorize a hold invoice it cannot read, so no scenario pays the escrow through the wallet yet.
  - The seller who made the order gets no cancel on the wallet pay screen, and reopening the trade lands on it again (MostroP2P/app#954).
- Filed from the same review: the fallback to manual payment says nothing about why (MostroP2P/app#955), the balance is never refreshed (MostroP2P/app#956), and the contract document omits the NWC identifiers (MostroP2P/app#957). The response correlation (MostroP2P/app#698) and plain-text secret storage (MostroP2P/app#689) were already open.
- **Web does not apply:** the app's Web build has no NWC wallet.

| Scenario | Linux run 2026-12-03 |
|---|---|
| `nwc_payment_refused_then_manual` | `20261203T142403Z-799df0133663` |
| `nwc_wallet_unreachable_then_manual` | `20261203T142621Z-836a900f91f6` |
| `nwc_invoice_fails_then_manual` | **fails** on the app at funding, `20261203T143536Z-114a1381039d`: the wallet fallback for the buyer invoice passed, and Alice's wallet pay screen then exposed no invoice (MostroP2P/app#953) |
| `nwc_happy_sell` | **fails** on the app, `20261203T135918Z-7ffc93d0c6af` (before the adapter learnt the wallet pay screen; the same screen has no invoice, MostroP2P/app#953) |
| `nwc_cancel_payment` | **fails** on the app, `20261203T143910Z-077e735e3f55`: no cancel on the wallet pay screen (MostroP2P/app#954) |
| `nwc_happy_buy` | not run: blocked by MostroP2P/app#953 |
| `nwc_wallet_survives_restart` | not run: blocked by MostroP2P/app#953 |

Earlier attempts the same day found three harness defects, fixed in this change:
- Bootstrap read the wallet disconnected while the app was still connecting (`20261203T113722Z-1da806387eeb`).
- The buyer-invoice step waited for `trade.addInvoice` after the app had handed in its wallet's invoice at the take (`20261203T141259Z-d963df48ae31`).
- `nwc_invoice_fails_then_manual` set its fault after the take, so it never fired (`20261203T142909Z-a07a0a344a5a`).

**Bond family, first live run 2026-10-18 on Linux** (spec 8.8):
- **Setup:**
  - App PR MostroP2P/app#846, head `0c1100c2`, app 2.0.17.
  - mostrod `main` at `f1f7a62` (v0.20.0), on a `stack up --bond` stack (daemon `ef1ca75a…`). The bond is 1% of the order, at least 1000 sats, asked of both sides, slashed on a waiting timeout, with half kept by the node.
  - Mortsom at this change.
- **Result: 14 passed, 1 failed, every cleanup clean.** The failure is a product one: the taker's app keeps a take whose bond lapsed (MostroP2P/app#849).
  - `taker_bond_expires_unpaid` against the fix branch (`fix/taker-bond-lapse` at `ac207d4e`): **passes**, `20261018T224436Z-0460d2323d34`. Bob's app closed the take one second after the daemon republished the order, still `pending`. It passes again after the branch's review round (`fd087999`), which closes the take only on that republish: `20261018T233720Z-b37649a0935a`.
  - Against app `main` (`989735f7`): **fails**, `20261018T225415Z-49e74f4d48b3`.
- `maker_bond_locked_before_publish` covers app #846's path: the maker pays the bond, and the order reaches the book and the app pending only then. The "order published" notification card itself cannot be read, because notification cards carry no automation identifiers.
- **Web was not run:** this host has no Chromium.

| Scenario | Linux run 2026-10-18 |
|---|---|
| `taker_bond_released_after_trade` | `20261018T214720Z-5f2ca00a94d9` |
| `seller_taker_bond_then_escrow` | `20261018T213151Z-67799ec50991` |
| `taker_bond_declined` | `20261018T213613Z-5336ded60a9a` |
| `taker_bond_expires_unpaid` | **fails** on the app, `20261018T213917Z-b736767e53c0`: Bob's app still holds the order 90 s after the daemon republished it, still `pending`, when his bond lapsed (MostroP2P/app#849) |
| `maker_bond_locked_before_publish` | `20261018T222108Z-894940572e6d` |
| `maker_bond_abandoned` | `20261018T221404Z-7e6f088df221` |
| `maker_bond_expires_unpaid` | `20261018T221549Z-2017e4b64030` |
| `bonds_released_by_solver_ruling` | `20261018T205053Z-801510f43014` |
| `buyer_taker_bond_slashed_on_timeout` | `20261018T220700Z-c9e4fb02e18e` |
| `seller_maker_bond_slashed_on_timeout` | `20261018T223012Z-e677050a9d87` |
| `seller_taker_bond_slashed_on_timeout` | `20261018T212507Z-c0b53202d2ad` |
| `buyer_maker_bond_slashed_on_timeout` | `20261018T215753Z-d53fe2db006c` |
| `taker_bond_slashed_by_solver` | `20261018T215131Z-4e0cc9552db5` |
| `maker_bond_slashed_by_solver` | `20261018T222337Z-bb644597aa9b` |
| `bond_claim_fails_then_replaced` | `20261018T204217Z-bba473f2c426` |

Earlier attempts the same day:
- **A first run of the family, before the review fixes**, passed the same fourteen (`20261018T190632Z-92d63bef22ab` to `20261018T202558Z-bdb56407652a`; `maker_bond_locked_before_publish` also `20261018T190302Z-421522140109`).
- Its `taker_bond_expires_unpaid` (`20261018T201130Z-a37bb3f5fe46`) waited for Bob's app until the order itself expired, then failed on Alice's. The scenario now bounds Bob's wait by `state_timeout`, so it fails where the defect is.
- **In the second run, seven scenarios failed between 20:55 and 21:25** (`20261018T205528Z-84db3570cce2` to `20261018T212250Z-7bdf8f3b3b21`).
  - Cause: the stack's newest block was two hours old, so LND reported itself unsynced and mostrod drained. Creates were refused and no claim was offered (runbook 2.5, #87).
  - After one block and the daemon's five minutes, all seven passed (the runs above).

**Re-verified 2026-10-14 on Linux against app `main` at `ae3fe214` and mostrod v0.19.3** (stack daemon
`6f11dd42…`), with the clients built from managed `main` and Mortsom carrying #67 to #76 (this record assumes they are merged: in particular spec 8.5's `released` comes
with #71): **26 passed, 0
failed, 8 skipped**, every cleanup clean. Keeping up with the app took the first-run node choice (#68), the
book a new order's close returns to (#69), `go_home` on a screen still drawing and a cleanup whose maker
already asked to cancel (#70), the trade actions read on the form a trade opens on (#72), the dispute a seller
releases under closing as `released` since mostro-core 0.17 (#71), and the app's launch query told from a
repeated action with mostrod v0.19.3 answering it (#74, #75). The seven interruption scenarios and
`nwc_cancel_payment` are skipped with their reason (#73). **Web was not re-run**: this host has no Chromium
(the `chromium-browser` package is the snap's wrapper and the snap is gone; #76 makes `doctor` say so).

| Scenario | Linux run 2026-10-14 |
|---|---|
| `happy_sell` | `20261014T045514Z-5722ecfe2ca9` |
| `happy_buy` | `20261014T045752Z-1bc901e8deea` |
| `range_order` | `20261014T050046Z-24b8cd4facaf` |
| `range_buy_order` | `20261014T050343Z-9e2cffd9f5f4` |
| `market_price_order` | `20261014T050653Z-d7b154c7176e` |
| `full_trade_with_rating` | `20261014T051003Z-879174d55cbe` |
| `cancel_before_taken` | `20261014T051424Z-ac923caa87a3` |
| `cancel_after_take_unpaid` | `20261014T051543Z-1e2ec57edc86` |
| `taker_cancel_at_taken` | `20261014T052135Z-9b05bc1559ef` |
| `cooperative_cancel` | `20261014T052559Z-ecdc39616b07` |
| `unilateral_cancel_rejected` | `20261014T052813Z-831faa0a012c` |
| `dispute_settled_by_solver` | `20261014T053039Z-dde615b9fd87` |
| `dispute_canceled_by_solver` | `20261014T053405Z-14c5103aca59` |
| `dispute_released_by_seller` | `20261014T053622Z-1f556738cc9c` (dispute `initiated` → `released`, the evidence spec 8.5 requires once #71 is merged; before it the spec still says `settled`) |
| `payout_fails_then_replaced` | `20261014T053925Z-a0108ca8ea03` |
| `payout_invoice_below_expiry_floor` | `20261014T054321Z-98b7c68dc368` |
| `payout_slots_capped_per_destination` | `20261014T054835Z-cb63eb7b7e05` |
| `buyer_invoice_deadline` | `20261014T061753Z-8a2d6e154e41` |
| `hold_invoice_expires` | `20261014T062152Z-df1b97bd9a3f` |
| `pending_order_expires` | `20261014T062553Z-fb7e82c618c5` |
| `unauthorized_actions_at_taken` (regression, first live pass) | `20261014T055549Z-13b7c84f1ea2` |
| `restart_at_pending` (recovery, first live pass) | `20261014T060021Z-cfd9508c1c6d` |
| `restart_at_taken` (recovery, first live pass) | `20261014T060359Z-7d2ea42728b4` |
| `restart_at_active` (recovery, first live pass) | `20261014T060835Z-aefa786b7ba8` |
| `restart_at_fiat_sent` (recovery, first live pass) | `20261014T061137Z-d7d0eedf7c25` |
| `restart_at_completed` (recovery, first live pass) | `20261014T061439Z-56f74e05f8f5` |

Failed attempts of 2026-10-13/14 against app `main`, each fixed by the PR named: every scenario stopped at
onboarding on the new node choice (`20261013T225554Z-32eb7e28e4c3`, #68); order-creating scenarios pressed a
vanishing `appbar.back` (`20261013T233431Z-e1c2145aa97c` and the batch after it, #69); `cooperative_cancel`
left Bob mid-navigation and its cleanup stopped at Alice's standing request (`20261014T003806Z-99954a200a88`,
#70; resolved by `cleanup` with the fix, `20261014T004410Z-d88da34cd0f2`); `dispute_released_by_seller`
waited for `settled` (`20261014T010246Z-1759d3ea8a20`, #71); `unauthorized_actions_at_taken` waited for the
detail on the pay form (`20261014T012411Z-e6d593b890f9`, #72); the five `restart_*` counted the launch's
`user-info` query (`20261014T012902Z-4b2650e58db0` to `20261014T014434Z-fec4d36076e5`, #74 and #75); the
seven interruption scenarios failed instead of being skipped (`20261014T014710Z-132adc0d236a` to
`20261014T021237Z-2a687770cdd3`, #73).

**Accepted: Linux 20/20, Web 20/20.** Every scenario of the happy-path, cancellation, expiration and
dispute families (spec section 8) is accepted on both platforms. The dispute family ran on 2026-09-10 with
the clients built from app branch `feat/mortsom-dispute-back-id` (`6222334`, the dispute screen's
`appbar.back`), each run registering its own solver with the daemon. The expiration
family ran on a stack rebuilt on 2026-09-10 for the declared `order_expiration_secs` of 600 (daemon
`6e18952f…`), with the clients built from app branch `feat/mortsom-order-expiry-define` (`d03afed`). All 2026-09-10 runs are on the Mortsom-owned stack (daemon
`f17567fc…`) with the app at `e8d7c06` (branch `feat/mortsom-range-and-rating-ids`).

**Re-accepted 2026-09-24 after the never-active cancel change** (spec 8.3: a cancel of an order that never
went active is proven by the relay's `canceled`, then by the maker's app no longer listing it on a loaded
My Trades). App v2 drops such a trade from My Trades since `b06ad0af` instead of showing it cancelled.
Clients built from app branch `feat/trades-list-state-ids` (`b186733`, `trades.empty` / `trades.error`);
Mortsom at `cf9c1d3` with the Linux accessibility and create-order adapter fixes applied. Linux: all three
affected cells. Web: `cancel_before_taken` and `range_order`; `range_buy_order` was re-accepted later the
same day (`20260924T204640Z-d7b1ffaaa5f6`, app `main` at `f15e6bc`), once Web reads found a replaced node
again: two earlier attempts had stopped before the remainder on a stale `order.id` read.

**Re-verified 2026-09-24/25: cancellation, payment-failure, dispute and expiration families** on both
platforms, with the clients built from app `main` at `f15e6bc`. Linux passed 13 of 14 and Web all 13 it ran,
each with verified cleanup. The run needed Mortsom #60 (a cancelled never-active order's payments are
verified by the relay once the maker's app drops it) and #61 (a Web text entry is read back even when the
browser answers past the deadline). The stack was rebuilt between the Web batches (daemon `5711a98d…`, then
`9cc66bab…`). `payout_fails_then_replaced` and `payout_slots_capped_per_destination` are accepted on Web
for the first time. `payout_invoice_below_expiry_floor` failed on Linux against that app: the app now checks
an invoice's expiry against the daemon's declared window before sending it and keeps submit disabled,
while the scenario waited for the daemon's refusal.

**`payout_invoice_below_expiry_floor` re-accepted 2026-09-25 on both platforms** with the app's own
verdict: app `main` at `42019bd` (MostroP2P/app#588 adds `invoice.check`), spec 8.6 accepting either
refusal. On both, the app refused the short invoice before sending it (`expires-too-soon`, submit
disabled), the order stayed waiting for Bob's invoice, and the proper invoice was judged `valid` and taken
by the daemon (book `in-progress`); the refused invoice never settled and cleanup was verified. The
daemon's own refusal, reached while the node's capabilities have not reached the app, did not occur live
and is covered only by the fixture tests.

| Scenario | Family | Linux | Web |
|---|---|---|---|
| `happy_sell` | happy-path | **Accepted** 2026-09-08, run `20260908T190151Z-d027fc8a5528`; again 2026-09-10 in the smoke family run, `20260910T010851Z-c8c1699bbd7d` | **Accepted** 2026-09-09, run `20260909T025026Z-034b13e4fb91`; again 2026-09-10, `20260910T021340Z-75803664d039` |
| `happy_buy` | happy-path | **Accepted** 2026-09-08, run `20260908T190424Z-85827b058763`; again 2026-09-10 in the smoke family run, `20260910T010635Z-39af8ec35ee8` | **Accepted** 2026-09-09, run `20260909T033857Z-e7b88a390989`; again 2026-09-10, `20260910T020954Z-4903a85e9ad9` |
| `range_order` | happy-path | **Accepted** 2026-09-10, run `20260910T005840Z-947a61b7b662`; re-accepted 2026-09-24, `20260924T004714Z-44f29b3921c2` | **Accepted** 2026-09-10, run `20260910T022005Z-f7291e5a978f`; re-accepted 2026-09-24, `20260924T010454Z-6bf23180168e` |
| `range_buy_order` | happy-path | **Accepted** 2026-09-10, run `20260910T053658Z-e0a210deca14`; re-accepted 2026-09-24, `20260924T005021Z-6104397e4289` | **Accepted** 2026-09-10, run `20260910T054723Z-05e6492912c8`; re-accepted 2026-09-24, `20260924T204640Z-d7b1ffaaa5f6` |
| `market_price_order` | happy-path | **Accepted** 2026-09-10, run `20260910T000326Z-0addeab149ad` | **Accepted** 2026-09-10, run `20260910T021649Z-1e0e801e1aa5`; re-accepted 2026-09-24, `20260924T213149Z-52da3bdff679` |
| `full_trade_with_rating` | happy-path | **Accepted** 2026-09-10, run `20260910T010128Z-5fb05c5eaf84`; re-accepted 2026-09-24 with the rating on the trade detail, `20260924T041848Z-0740edc197d1` | **Accepted** 2026-09-10, run `20260910T020544Z-f942ddcef9b1`; re-accepted 2026-09-24 with the rating on the trade detail, `20260924T170122Z-3d9881397ddb` |
| `cancel_before_taken` | cancellation | **Accepted** 2026-09-10, run `20260910T000205Z-e9bffac02708`; again in the smoke family run, `20260910T010459Z-d19a13953368`; re-accepted 2026-09-24, `20260924T004548Z-77772f303c99`; re-verified 2026-09-24, `20260924T223943Z-43be7ce9adfd` | **Accepted** 2026-09-10, run `20260910T011431Z-eea18b36f496`; re-accepted 2026-09-24, `20260924T010226Z-7b1aa12c201e`; re-verified 2026-09-25, `20260925T003056Z-500bdf99a7c9` |
| `cancel_after_take_unpaid` | cancellation | **Accepted** 2026-09-10, run `20260910T003143Z-95733e80e9ec` (the daemon republished the order as pending 175 s after the take); re-verified 2026-09-24, `20260924T232005Z-33dd7ba61bbb` | **Accepted** 2026-09-10, run `20260910T012237Z-b281ee1c1439` (family batch); re-verified 2026-09-25, `20260925T004853Z-bbe9192615bd` |
| `taker_cancel_at_taken` | cancellation | **Accepted** 2026-09-10, run `20260910T002521Z-4b4fde2673ae`; re-verified 2026-09-24, `20260924T231035Z-dfd202841640` | **Accepted** 2026-09-10, run `20260910T011604Z-5d1f4ddb0661` (family batch); re-verified 2026-09-25, `20260925T003323Z-6d4ecda8063e` |
| `cooperative_cancel` | cancellation | **Accepted** 2026-09-10, run `20260910T002711Z-e02786ef112e`; re-verified 2026-09-24, `20260924T231512Z-50e71e7c7c21` | **Accepted** 2026-09-10, run `20260910T011803Z-17007d8cd2a8` (family batch); re-verified 2026-09-25, `20260925T004008Z-685ab1438418` |
| `pending_order_expires` | expiration | **Accepted** 2026-09-10, run `20260910T070452Z-25eb0c704486` (the daemon expired the order 657 s after creation; the book carried `canceled`); re-verified 2026-09-24, `20260924T235817Z-7b22201b0d66` | **Accepted** 2026-09-10, run `20260910T081253Z-df98b81090c1` (third attempt; see the open Web flake below); re-verified 2026-09-25, `20260925T035137Z-37b29b292ec2` (second attempt; the first never loaded Bob's client) |
| `hold_invoice_expires` | expiration | **Accepted** 2026-09-10, run `20260910T064434Z-c663f82bd44a` (family batch); re-verified 2026-09-24, `20260924T235000Z-5e9e8aa29574` | **Accepted** 2026-09-10, run `20260910T072145Z-69fcdb0ab80f` (family batch); re-verified 2026-09-25, `20260925T025101Z-468de876ac30` (the scenario passed; its payment recovery was resolved by `cleanup` after #60, `20260925T032427Z-69670e2dd2dc`) |
| `buyer_invoice_deadline` | expiration | **Accepted** 2026-09-10, run `20260910T064027Z-fce2b2d421e5` (family batch; hold refunded); re-verified 2026-09-24, `20260924T235415Z-05b1372552e3` | **Accepted** 2026-09-10, run `20260910T071729Z-c61799b99dc1` (family batch; hold refunded); re-verified 2026-09-25, `20260925T033527Z-b2f6a33108f0` |
| `unilateral_cancel_rejected` | cancellation | **Accepted** 2026-09-10, run `20260910T002921Z-704f54b3ff05`; re-verified 2026-09-24, `20260924T231734Z-5292e0440bd3` | **Accepted** 2026-09-10, run `20260910T012017Z-0e1186dbd6e7` (family batch); re-verified 2026-09-25, `20260925T004429Z-ffecab048591` |
| `dispute_settled_by_solver` | dispute | **Accepted** 2026-09-10, run `20260910T115327Z-f2a515741b09` (dispute initiated → in-progress → settled; hold and payout settled once each); re-verified 2026-09-24, `20260924T234120Z-2764eb35752f` | **Accepted** 2026-09-10, run `20260910T120310Z-ca276d92a07b`; re-verified 2026-09-25, `20260925T023558Z-db98195dc962` |
| `dispute_canceled_by_solver` | dispute | **Accepted** 2026-09-10, run `20260910T115609Z-0039c33d54ae` (dispute initiated → in-progress → seller-refunded; hold refunded); re-verified 2026-09-24, `20260924T234416Z-ccbd9dc9ef83` | **Accepted** 2026-09-10, run `20260910T120645Z-b8e2f466b31e` (hold refunded); re-verified 2026-09-25, `20260925T024131Z-c9cdd70ad5ff` |
| `payout_fails_then_replaced` | payment-failure | **Accepted** 2026-09-10, run `20260910T230415Z-d1899f794311` (hold settled once; withdrawn invoice `1d59302a…` never settled; replacement settled once; both apps completed; again 2026-09-11 in the family run, `20260911T000038Z-bcaf43c223ef`); re-verified 2026-09-24, `20260924T233030Z-ae4a2de252e4` | **Accepted** 2026-09-25, run `20260925T021637Z-254b15825dd8` (hold settled once; withdrawn invoice never settled; replacement settled once; both apps completed) |
| `payout_invoice_below_expiry_floor` | payment-failure | **Accepted** 2026-09-10, run `20260910T222335Z-0280ef09fd9f` (invoice `7405e1e7…` refused with `invoice.error`, a proper one accepted, no payment; sweep cancelled the order; again 2026-09-11 in the family run, `20260911T000325Z-1d7eb0d00a40`); **fails** 2026-09-24 against app `main` `f15e6bc`, run `20260924T232600Z-161524e6564e` (the app refuses the short-lived invoice locally; see above); **re-accepted** 2026-09-25 with the app's verdict, `20260925T191709Z-1808d0cf2260` (refused by the app as `expires-too-soon`; the proper one `valid`) | **Accepted** 2026-09-25, run `20260925T185803Z-e5379658a4a9` (refused by the app as `expires-too-soon`; the proper one `valid` and taken; no payment) |
| `payout_slots_capped_per_destination` | payment-failure | **Accepted** 2026-09-10, run `20260910T235331Z-93b77b09d64d` (two payouts held on Bob's node, the third stayed `open` for the quiet window, dispatched after the first settled; three payouts and three holds settled once each; again 2026-09-11 in the family run, `20260911T000523Z-e462512985e1`); re-verified 2026-09-24, `20260924T233414Z-6a1cff03fd4a` | **Accepted** 2026-09-25, run `20260925T022234Z-391adf9a88a4` |
| `dispute_released_by_seller` | dispute | **Accepted** 2026-09-10, run `20260910T115806Z-c9f7dfc464fd` (dispute initiated → settled on the release); re-verified 2026-09-24, `20260924T234702Z-41d63eaf3b89` | **Accepted** 2026-09-10, run `20260910T120935Z-ee1fb55d8b99`; re-verified 2026-09-25, `20260925T024541Z-262f85f6d2c6` |

## Live attempts

Newest first. Run artifacts are under gitignored `artifacts/<run-id>/`.

| Run | Platform | Scenario | Reached | Failure |
|---|---|---|---|---|
| `20260925T191709Z-1808d0cf2260` | Linux | payout_invoice_below_expiry_floor | **Passed.** The app refused the short invoice before sending it (`expires-too-soon`); the order stayed waiting for Bob's invoice; the proper one was judged `valid` and taken, book `in-progress` | None. App `main` at `42019bd`; cleanup verified |
| `20260925T185803Z-e5379658a4a9` | Web | payout_invoice_below_expiry_floor | **Passed.** As on Linux | None. Carried the fix for the attempt below |
| `20260925T182417Z-014717ad87ae` | Web | payout_invoice_below_expiry_floor | The app refused the short invoice (`expires-too-soon`); the proper one was judged `valid`, submitted and taken by the daemon (book `in-progress`) | Test infrastructure: `read invoice.check: webdriver no such element`. After the press, the adapter found `invoice.check` still on screen and read it as the form left for the trade detail. Fixed in the same change: a verdict gone by the read is no verdict yet. Cleanup verified; nothing settled |
| `20260925T180604Z-cbfc1fbadf15` | Linux | payout_invoice_below_expiry_floor | **Passed.** As `20260925T191709Z-1808d0cf2260`, before the read fix | None |
| `20260925T034223Z-6953d4bfd937` | Web | pending_order_expires | Bootstrap: Bob's client never rendered | Test infrastructure: Bob's page stayed blank; Chromium aborted the app's WebAssembly load (`WebAssembly compilation aborted: Network error: Response body loading was aborted`), so neither the walkthrough nor the order book appeared. No order was created; cleanup verified. Rerun passed, `20260925T035137Z-37b29b292ec2` |
| `20260925T025101Z-468de876ac30` | Web | hold_invoice_expires | **Scenario passed.** The hold expired unpaid; the relay showed the order cancelled and neither app listed it | Harness: payment recovery looked for the cancelled never-active order in Alice's My Trades, which app v2 no longer lists (`trades.item.… did not appear`). Fixed in #60; resolved by `cleanup` from `main`, `20260925T032427Z-69670e2dd2dc`: the relay shows it cancelled and Bob's invoice has no settled record |
| `20260925T005654Z-698c1a59c920` | Web | payout_fails_then_replaced | Hold settled at the release (1005 sats); the daemon's payout failed on the withdrawn invoice and asked Bob for a new one; Bob's replacement form open | Test infrastructure: `type into invoice.text: text-entry deadline: public value mismatch`. The browser answered slowly (the focusing click took 2 s) and the 5 s deadline cut the entry after the keys were sent, before the read-back; the field showed the whole invoice. Fixed in #61. Cleanup cannot hand in a replacement invoice, so the daemon kept Bob's 995 regtest sats: the stack was torn down and the journal closed with `recovery abandon --reason stack-destroyed`. **Abandoned; the run is failed and unverified** |
| `20260924T232600Z-161524e6564e` | Linux | payout_invoice_below_expiry_floor | Bob's invoice form with the short-lived invoice typed | Automation contract: `buyer invoice field did not keep the supplied invoice with submit enabled`. The app now refuses an invoice that expires within the daemon's declared window locally, before sending it; the scenario expects the daemon's refusal. Needs `invoice.check` in the app and a spec 8.6 change. Cleanup verified |
| `20260924T224109Z-cae5bc8a8112` | Linux | taker_cancel_at_taken | **Scenario passed.** Bob cancelled at taken; Alice's order returned to pending, and the cleanup sweep cancelled it | Harness: payment recovery looked for the cancelled never-active order in the maker's My Trades (`trades.item.… did not appear`). Fixed in #60; resolved by `cleanup` with the fix |
| `20260924T213149Z-52da3bdff679` | Web | market_price_order | **Passed.** Sell order at market (+0%, 1000 ARS) with no sats amount; the daemon priced the take (hold 739 sats); hold and payout settled once each; both apps at `pending-rating`. Mortsom `main` at `8cf6f39`, app `main` at `f15e6bc` | None |
| `20260924T204640Z-d7b1ffaaa5f6` | Web | range_buy_order | **Passed.** Hold 1478 and payout 1464 sats once each; remainder listed pending for Bob, cancelled, relay `canceled`, then no longer listed | None. Bob's `order.id` read answered `stale element reference` once, on the trade detail redrawing for its countdown; the read found the node again and read the order id 22 ms later |
| `20260924T170122Z-3d9881397ddb` | Web | full_trade_with_rating | **Passed.** Trade completed; Alice, then Bob, rated five stars on the trade detail; the daemon published a reputation update after each | None. Carried the Web press fix (#55) |
| `20260924T043038Z-bd86b58be364` | Web | full_trade_with_rating | Bob took the order; no hold paid | Test infrastructure: `tap nav.trades: press deadline: never came to rest`. The press deadline cut a click the browser was still answering (3.2 s on this host), reported as unsent. Fixed in #55. Recovery then stalled on the same cut and on reading the state of the never-active trade the app had dropped after the maker's cancel; resolved by `cleanup` once both fixes were in (`20260924T164759Z-e5668bcf5e7a`, relay `canceled`, no payment) |
| `20260924T041848Z-0740edc197d1` | Linux | full_trade_with_rating | **Passed.** Same as the Web pass | None |
| `20260924T012357Z-0fd3fb2620d7` | Web | range_buy_order | Alice paid the hold; Bob's trade detail on "send fiat", its countdown redrawing every second | Test infrastructure: `read order.id: stale element reference`. The Web driver re-finds an element on input and taps but not on a label read, and the countdown replaces the node between find and read. Same as the attempt below; before the remainder step. Trade settled by cleanup (hold and payout once each), no journal left |
| `20260924T010950Z-5559929ec907` | Web | range_buy_order | As above | As above: stale `order.id` read. Cleanup healthy |
| `20260924T010454Z-6bf23180168e` | Web | range_order | **Passed.** Remainder listed pending for Alice, cancelled, relay `canceled`, then no longer listed | None |
| `20260924T010226Z-7b1aa12c201e` | Web | cancel_before_taken | **Passed.** Relay `canceled`, then no longer listed on Alice | None |
| `20260924T005021Z-6104397e4289` | Linux | range_buy_order | **Passed.** Hold 1484 and payout 1470 sats once each; remainder listed pending for Bob, cancelled, relay `canceled`, then no longer listed | None |
| `20260924T004714Z-44f29b3921c2` | Linux | range_order | **Passed.** Hold 1484 and payout 1470 sats once each; remainder listed pending for Alice, cancelled, relay `canceled`, then no longer listed | None |
| `20260924T004548Z-77772f303c99` | Linux | cancel_before_taken | **Passed.** Relay `canceled`, then no longer listed on Alice | None |
| `20260923T211957Z-25960c9fd22b` | Linux | range_order | Trade settled; remainder adopted and cancelled, relay `canceled` | Harness: waited for Alice's app to show the remainder cancelled, but app v2 drops a never-active trade from My Trades (`b06ad0af`). Fixed by the spec 8.3 change. Cleanup healthy |
| `20260923T211408Z-9842b0227b84` | Linux | range_buy_order | As above, with Bob as maker | As above |
| `20260923T210112Z-07a42d3e1a51` | Linux | full_trade_with_rating | Trade completed; both apps at `pending-rating` | Adapter: waited for `trade.rate`, which the app's trade-screen redesign (`046fe41`) removed; the stars and submit are on the completed trade itself. Fixed by rating there directly. Cleanup healthy |
| `20260923T193220Z-7e10e6e21927` | Linux | cancel_before_taken | Alice cancelled; relay `canceled` | As above: the app dropped the trade instead of showing it cancelled |
| `20260910T233238Z-f2d39b37d22b` | Linux | `payout_slots_capped_per_destination` | first trade at fiat-sent; second create form filled | Product: `order.create.submit` stayed disabled on the second create form of the session, with every field showing its value and the preview priced, even after the method and price were typed again. Recovered with `cleanup --attribute-order alice=none`. Fixed in the adapter by leaving the form and filling a fresh one once (see the open note below). |
| `20260910T230716Z-be358da32fa8` | Linux | `payout_slots_capped_per_destination` | first trade at fiat-sent; second create form filled | Test infrastructure: tap on `order.create.submit` refused ("control exposes no default user action"): the same disabled submit, seen through AT-SPI. Recovered with `cleanup --attribute-order alice=none`. |
| `20260910T111844Z-287ee1abca1a` | Linux | dispute_settled_by_solver | Bob opened the dispute; the daemon published it `initiated` | Two gaps. Bob's app pushed its dispute screen, whose back button carried no `appbar.back`, so no later observation could leave it (app fix: the dispute screen's back button is tagged). The solver's registration had been dropped by the daemon without a word: `admin-add-solver` fails the daemon's structural check without a message id (harness fix: a fresh id is set, and settle/cancel travel on the dispute wrapper, as the reference client does). The stuck dispute was closed by the operator tool (`solve … cancel`, `canceled-by-admin`, escrow returned) and the run resolved by `cleanup` (`20260910T115019Z-350c2b31b041`) |
| `20260910T075757Z-82bc2e9e7752` | Web | pending_order_expires | The daemon expired the order; Alice's Web client logged the book's `canceled` for it (`status order=… wire=Canceled local=Pending applies=true`) and its browser died on the next line, while Bob's lived on | **Open Web flake.** Same death as the attempt below, now with the client's console kept (`alice/app.log`): no error before the end. The verbose ChromeDriver log was not on. The harness now stops a wait after three consecutive infrastructure failures (`ae1b549`) instead of polling a dead session for 15 minutes. Resolved by `cleanup` (`20260910T081037Z`, order already closed, no payment) |
| `20260910T072641Z-1cb58f8f9805` | Web | pending_order_expires (last of the `--tag expiration` batch) | The daemon expired the order at 07:38:06; Alice's browser closed its relay connection 76 ms later and was gone | Alice's Chromium died as her client processed the expiry; Bob's stayed. No crash record (verbose driver log off, console log not yet kept on Web). Resolved by `cleanup` (`20260910T075336Z`, order already closed, no payment) |
| `20260910T064831Z-14808998df9f` | Linux | pending_order_expires | The daemon expired the untaken order 657 s after creation (`Order id … is expired`, status `expired`) | Harness: the wait asked the relay for `expired`, but the daemon publishes every order closed without a trade as `canceled` on the book (`create_status_tags`). Fixed in `73b753c`: the book's `canceled` is accepted for an expired untaken order. Cleanup healthy, no payment |
| `20260910T054152Z-af527d9fa59c` | Web | range_buy_order | Bob's create form: currency picked | The currency picker was still open when the harness typed the range minimum (`text-entry deadline: public value mismatch`); the known Web picker flake. No order was created (no daemon order event in the run window), so the journal was resolved with `cleanup --attribute-order bob=none`. Re-run passed |
| `20260910T015130Z-a242d7d4309a` | Web | full_trade_with_rating | Bring-up: Alice onboarded; Bob's browser session dropped during launch (`clear app: error sending request`), so the identity check saw one identity | Environment. Resolved by `cleanup` (`20260910T015130Z`, no order, storage removed). Re-run passed; the family was then run one scenario at a time |
| `20260910T012740Z-39a56d852673` | Web | full_trade_with_rating (first of the `--tag happy-path` batch) | Order created, taken, invoice provided, hold `ab508538…` paid by Alice; both browsers then closed their connections at once | Environment: the host attempted to suspend at 01:29:06 (`systemd-suspend.service` in the system log) and both Chromium sessions died. The batch stopped and listed the rest as not run. `cleanup` run `20260910T013000Z-1ffcb8135701` reopened the retained profiles, cancelled cooperatively, verified the hold refunded (0 settled records) and removed the profiles |
| `20260910T005258Z-ca31cbded8af` | Linux | range_order | Trade settled; the daemon sent the remainder's `new-order` to the next trade key, the app received it and left it untouched | The daemon's payload names no trade keys (a create's confirmation does not either), so the adoption check on `seller_trade_pubkey` never matched. App `e8d7c06` adopts by the trade index the daemon echoes from the release. Cleanup healthy; the unadopted remainder expired on the daemon |
| `20260910T004513Z-b3c91a139dce` | Linux | range_order | Trade settled; the daemon created the remainder and sent its `new-order` to the next trade key | The app's bulk kind-14 filter refresh was not confirmed by the relay before the release went out and the message never reached the handler. App `2917ecc` also opens the per-trade subscription a create relies on for the next key, awaited before publishing. Cleanup healthy |
| `20260910T003606Z-d7a4dab2ed18` | Linux | range_order | Trade settled (hold 1612 sats, payout 1596 sats, once each) | Daemon: `handle_child_order failed (Release without NextTrade); skipping remainder`. App v2 sent no `next_trade` in the release, so no remainder was ever published. App `83d9b8a` derives a fresh trade key for a range order it sold, covers it and sends it as `NextTrade`; the remainder's `new-order` is adopted as a maker trade. Cleanup healthy |
| `20260910T002034Z-5cf09c98d9c3` | Linux | taker_cancel_at_taken | The daemon republished the order and Alice's client resynced it to pending (app `8e12332`, seen in the client log the harness now keeps) | Harness: `wait_app_state` read the pay-invoice form Alice still had open from the take, which reports `waiting-payment` for as long as it is on screen. Fixed in `c7e8b67`: a wait for pending, cancelled or expired reads the trade detail. Cleanup healthy |
| `20260910T001441Z-2f47e5c93651` | Linux | taker_cancel_at_taken | As below, with the app fix built in | Could not be diagnosed: the client's own log lived in the profile cleanup removes. Harness `d945470` keeps `app.log` (and ChromeDriver's `driver.log`) per actor in the run artifacts. Cleanup healthy |
| `20260910T000547Z-0d37e4dd35e1` | Linux | taker_cancel_at_taken | Bob cancelled; the daemon republished the order as pending and sent Alice a `new-order` with the order in pending | App v2 applied `new-order` only to a create it was waiting for, so Alice's trade stayed `waiting-payment` until the 30-minute stale sweep. App `8e12332` resyncs a waiting maker trade to pending on that message. Cleanup healthy |
| `20260909T235802Z-9f7e720e17bf` | Linux | cancel_before_taken | Alice cancelled her pending order; her app and the relay showed it cancelled | Harness: `expect_cancelled` asked Bob's app too, and Bob never listed an order he had not touched. Fixed in `c7e8b67`: only the order's parties are asked. Cleanup healthy, no payment |
| `20260909T180201Z-8743a4025779` | Linux | happy_buy | **Passed** on the Mortsom-owned stack (`mortsom stack up`, no Ortsom checkout) | None. Hold and payout settled once each; order resolved |
| `20260909T175938Z-905f12907c4d` | Linux | happy_sell | **Passed** on the Mortsom-owned stack (`mortsom stack up`, no Ortsom checkout) | None. Hold and payout settled once each; order resolved |
| `20260909T122846Z-31d9701a9752` | Web | happy_sell | **Passed** on app `f1f995f` (book event checked for order id, lock acquisition races the request promise) | None. Hold and payout settled once each |
| `20260909T114337Z-b620dfafd3fc` | Web | happy_sell | **Passed** on app `59a047e` (origin-wide Web Locks around document writes, guarded payout write, author check on fetched events) | None. Hold and payout settled once each |
| `20260909T110604Z-a5d6eaee777a` | Web | happy_buy | **Passed** on app `0e65bd0` (seller completes from the public success event) | None. Hold and payout settled once each. Part of the 2026-09-09 four-cell timing batch |
| `20260909T103926Z-8587e76354b9` | Web | happy_buy | Daemon paid Bob; Alice's Web client stayed on `payout-pending`, also after the first recovery restart | Root cause found: the daemon sends `PurchaseCompleted` to the buyer only; the seller learns of the payout from the public `success` event, and the app's stale sweep ignored `SettledHoldInvoice`, so a missed event was never repaired. App `0e65bd0` confirms the payout against the book for a minute after the escrow settles and lets the sweep complete such trades. Harness `7966a5b` resolves such a journal on the daemon's `success` plus one settled record per hash. Resolved by cleanup, both settlements verified |
| `20260909T103509Z-4b2f0aabf959` | Web | happy_sell | **Passed** on app `93719ec` | None. Part of the timing batch |
| `20260909T102900Z-eda642371033` | Web | happy_sell | Both browsers closed at the release step with the hold in flight | Environment: both Chromium processes died simultaneously; cooperative cancel through recovery released the 1005 sats. Cleanup healthy |
| `20260909T102645Z-b25c3889174b` | Linux | happy_buy | **Passed** on app `0e65bd0` Linux bundle | None. Part of the timing batch |
| `20260909T102431Z-d0d733b2c3a9` | Linux | happy_sell | **Passed** on app `0e65bd0` Linux bundle | None. Part of the timing batch |
| `20260909T101325Z-f250eea4b457` | Web | happy_sell | **Passed** on app `93719ec` (review fixes on app PR #408: serialised IndexedDB patches, spec aligned) | None. Hold and payout settled once each. Harness `4bb36bd` |
| `20260909T100500Z-dfd813ba075c` | Web | happy_sell | Alice's pay screen never rendered after Bob's invoice | App build `b8e3883` held one IndexedDB transaction across awaits; the write hit an inactive transaction and the hold invoice was never stored. Replaced by an async lock in `93719ec`. Cleanup healthy, no payment |
| `20260909T095315Z-d4be48bb4aaf` | Web | happy_sell | Daemon reached `success` and paid Bob; Alice's Web client stayed on `payout-pending` for 90 s | The live `PurchaseCompleted` message was not applied by Alice's client until it restarted; `cleanup` reopened both clients, saw completed on each and verified both settlements once. App product flake to watch (build `e3ac458`) |
| `20260909T065642Z-a9d467b16107` | Web | happy_buy | **Passed** again after the review fixes on PR #18 (relay-audited attributions, invoice request observed as the trade reopening on its form) | None. Hold settled once on Alice, payout once on Bob. Harness `4bb36bd` |
| `20260909T033857Z-e7b88a390989` | Web | happy_buy | **Passed.** Order `e03c537d-30ac-4f47-82cd-35ed988b4e8c`: Bob created the buy, Alice took and paid hold `353bb042…`, Bob provided the invoice once the daemon asked, fiat sent, released; both clients completed | None. Hold settled once on Alice (1005 sats), payout once on Bob (995 sats). Resolved, nothing retained. Harness `40377ea`, app `e3ac458` |
| `20260909T025026Z-034b13e4fb91` | Web | happy_sell | **Passed.** Order `0620785e-a819-487b-8c04-dfbd4822c716`: created, taken, invoice, hold `e185d552…` paid, fiat sent, released; relay `success`; both clients completed | None. Hold settled once on Alice (1005 sats), payout once on Bob (995 sats). Resolved, nothing retained. Harness `123ff35`, app `e3ac458` |
| `20260909T02*` and `20260909T03*` (nine runs) | Web | both | Diagnostic attempts between the two passes | Each was recovered with verified cleanup and no settled payment: two browser deaths under the environment's memory guard (one with a hold in flight, released by cooperative cancel), a lost submit press, a currency pick the picker ignored, a focusing click landing on the currency row, a dropped buyer invoice, an order-id readout read mid-transition, and two submissions that produced no order (closed with `--attribute-order actor=none`). Fixes: `1e4ae9a`, `123ff35`, `c0faa5a`, `2f2361c`, `27b8bf2`, `40377ea` |
| `20260909T005557Z-bf36f2d729bf` | Web | happy_sell | Alice submitted the sell order; the daemon saved `2ff23833-e73f-4ef3-8387-4dc5e0ebf37b` | Same symptom as the run below with the IndexedDB trades store already built in (app `fe7fd55`): the Dart bootstrap never called `init_db` on the web, so `db()` stayed unset and nothing persisted. Fixed in app `def4d40`. The journal was resolved with `cleanup --attribute-order alice=…` once the daemon expired the order; no payment |
| `20260908T190651Z-8031670f7eb5` | Web | happy_sell | Alice submitted the sell order; the daemon saved `3d2c95a2-1209-4e9a-b7b1-10150154213d` as pending | Alice's Web app never listed the trade: "Mis operaciones" stayed empty. App v2's IndexedDB backend (`rust/src/db/indexeddb.rs`) implements only chat messages and settings; `save_trade`, `get_trade` and trade listing are stubs pending the app's issue #233. No payment. The pending order expires on the daemon after its one-hour limit. The journal has an unresolved submission and its Web profile is **retained**; see HANDOFF |
| `20260908T190424Z-85827b058763` | Linux | happy_buy | **Passed** on the first attempt. Order `c31c3647-2098-4b5a-a3e7-8a3b32831cdc`: Bob created the buy, Alice took it and paid hold `ee711130…`, Bob provided invoice `fbca5acb…`, fiat sent, released; both clients completed | None. Hold settled once on Alice (1005 sats), payout settled once on Bob (995 sats), zero fees. Resolved, nothing retained. Harness `c39881e`, app `0ed7efb` |
| `20260908T190151Z-d027fc8a5528` | Linux | happy_sell | **Passed.** Order `02f4840d-74f0-470f-96ed-86d86a48ff38`: created, taken, buyer invoice `3327cca6…`, hold `65e91e73…` paid by Alice, fiat sent, released; relay published `success`; both clients showed completed | None. Hold settled once on Alice's node (1005 sats), payout settled once on Bob's node (995 sats), zero fees. Order resolved, no retained storage. Harness `c39881e`, app `0ed7efb`, mostrod 0.18.7 |
| `20260908T184853Z-a78aaa152518` | Linux | happy_sell | Both apps showed the order `active` after Alice paid the hold | The narrative waited for a public relay event with status `active`, which the daemon never publishes: the book keeps `in-progress` from the take until the order closes and tells only the parties about `active`. The fake daemons in tests published it, hiding the mismatch. Fixed in the following commit. Cleanup cancelled the order through both clients with relay confirmation; hold payment FAILED, no settlement, profiles removed |
| `20260908T171517Z-a54d8617c8eb` | Linux | happy_sell | Order created and taken, buyer invoice provided, hold invoice paid by Alice | Post-payment lookup of Alice's outgoing hash used `lookup_invoice`; LND answered `Unknown: there are no existing invoices` and only `NotFound` was treated as a miss. Fixed in `8de9f4e`. Cleanup then trusted Alice's screen, which app v2 marks `cancelled` on her request alone, while the daemon had only opened a cooperative cancel and held her 1005 sats for over an hour. Fixed in `aaa0615` and `869644a` (relay-confirmed closure, counterpart escalation). Recovery also hit a relay-list draw race, fixed in `30c3298`. Resolved by `cleanup` run `20260908T184549Z-220e080dd721`: relay `canceled`, hold payment FAILED, profiles removed |
| `20260908T161350Z-259115af1b1c` | Linux | happy_sell | Order created and taken | Bob landed on the buyer invoice form while the adapter waited for an order-detail status node. Fixed in harness `e846715` and app `0ed7efb` |
| `20260908T161029Z-86b51b35d10b` | Linux | happy_sell | Bootstrap | Native identifier parser rejected relay IDs containing `ws://`. Fixed in `dd77f75` |
| `20260908T160318Z-e617fd03c704` | Linux | happy_sell | Order created | Bob could not locate the merged native book-tab label. Fixed in `b6bec7c` |

## Known app v2 product issues

### A taker's lapsed bond stays in My Trades (open, MostroP2P/app#849)

mostrod tells a taker nothing when their bond lapses unpaid: it republishes the order `pending`. The app closes the take at the bolt11's expiry, but only from the pay-bond screen's countdown or the stale sweep, every 30 minutes. A taker on any other screen keeps the take until the sweep or the order's own expiry (`20261018T201130Z-a37bb3f5fe46`: eight minutes, until the order expired). The fix arms a close at the deadline wherever the user is.

### Second create form of a session keeps submit disabled (open)

Twice on 2026-09-10 (`20260910T230716Z-be358da32fa8`, `20260910T233238Z-f2d39b37d22b`) the second order Alice
created in one session showed the amount, the currency, the custom payment method and the fixed price, and
the preview priced the order, while `order.create.submit` stayed disabled; typing the method and the price
again changed nothing. Leaving the form with `order.create.cancel` and filling a fresh one submits at once
(`20260910T235331Z-93b77b09d64d`, three orders in one session). The form's validity is
`hasPayment && sats && amount` over Riverpod state that the screen resets in a microtask on `initState`; the
custom-method text is visible while its provider reads empty, which points at that reset racing the
section's `TextEditingController` on a reopened screen. To be filed against `MostroP2P/app`; the adapter's
refill is a workaround, not a fix.

### Web client can die when its own pending order expires (open)

In two of three `pending_order_expires` attempts on Web (2026-09-10) Alice's Chromium died the moment her
client applied the book's `canceled` for her own pending order, with `MyOrderScreen` open; Bob's browser
was unaffected and the Linux client handles the same event fine. The third attempt, with
`MORTSOM_WEBDRIVER_VERBOSE=1` (ChromeDriver's full log kept as `driver.log`), passed and showed no crash.
Next time it happens with the verbose log on, the DevTools events around the death will say whether the
page crashed or was detached. Until then the cell is accepted on its passing run.

### Web build did not persist trades (fixed locally 2026-09-09)

Two independent causes, both fixed on the app's `feat/mortsom-linux-accessibility` branch, upstream PR
MostroP2P/app#408: the `wasm32` storage backend stubbed every trade operation (`fe7fd55` adds the `trades` and
`trade_keys` IndexedDB stores, part of app issue #233), and the Dart bootstrap skipped `init_db` on the web
altogether (`def4d40`), which also meant the "implemented" web chat store had never been opened.

### Optimistic cancel label

`cancel_order` in the app's Rust core (`rust/src/api/orders.rs`) marks the trade `Canceled` in the local
database as an optimistic update regardless of the order's status. For an `active` or `fiat-sent` order the
daemon only opens a cooperative cancel and keeps the seller's hold, so the requesting user sees "cancelled"
while their sats are still escrowed. The app's own FSM (`rust/src/mostro/fsm.rs`) already says the status
must not change on a cooperative cancel request. Mortsom no longer trusts that label; the app should apply
the FSM transition instead of a blanket `Canceled`. To be filed against `MostroP2P/app`.

## Recording a pass

Add the run ID, platform, scenario, the order ID, both settled payment hashes (redacted to a prefix) and the
artifact path. Change the cell to **Accepted** only when `summary.json` reports the scenario passed and
`cleanup.json` reports every order resolved and no retained storage.
