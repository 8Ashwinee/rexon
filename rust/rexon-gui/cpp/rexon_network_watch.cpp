#include "rexon_network_watch.h"

#include <QtCore/QObject>
#include <QtNetwork/QNetworkInformation>

namespace {
int32_t g_state = -1; // -1 — not asked yet, otherwise the answer
}

extern "C" int32_t rexon_network_watch(RexonNetworkOnline on_online)
{
    if (g_state >= 0)
        return g_state;
    g_state = 0;
    if (on_online == nullptr
        || !QNetworkInformation::loadBackendByFeatures(QNetworkInformation::Feature::Reachability))
        return g_state;
    QNetworkInformation *info = QNetworkInformation::instance();
    if (info == nullptr)
        return g_state;
    QObject::connect(info, &QNetworkInformation::reachabilityChanged, info,
                     [on_online](QNetworkInformation::Reachability r) {
                         if (r == QNetworkInformation::Reachability::Online)
                             on_online();
                     });
    g_state = 1;
    return g_state;
}
