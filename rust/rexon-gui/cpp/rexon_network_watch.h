// «The network is back» from the system, for resuming a translation model
// download the person asked for while offline.
//
// There is no decision here: whether anything waits for the network and
// what to resume is known to the core (`translator_models::FailureMemory`)
// and carried out by rust/rexon-gui/src/translate_models_actions.rs. This
// file only asks Qt's QNetworkInformation for reachability reports — the
// system's own (NetworkManager, GLib's GNetworkMonitor), never a poll or a
// probe of our own — and calls Rust when the state turns Online.
//
// Why a shim: cxx-qt-lib has no QtNetwork bindings.
#pragma once

#include <cstdint>

extern "C" {

// The state became Online. Called in the GUI thread.
typedef void (*RexonNetworkOnline)();

// Start listening (once per process; later calls only answer). Call from the
// GUI thread. 1 — listening; 0 — Qt has no backend with reachability here
// (no NetworkManager/GLib plugin): nothing will be reported, and a failed
// download stays with its «Try again» button.
int32_t rexon_network_watch(RexonNetworkOnline on_online);

} // extern "C"
