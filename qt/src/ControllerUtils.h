#pragma once

#include "BridgeClient.h"
#include "rust/cxx.h"

#include <QByteArray>
#include <QJSEngine>
#include <QQmlEngine>
#include <QString>
#include <QStringList>

namespace stremio::qt {

inline rust::Str toRustStr(const QByteArray& bytes) {
    return rust::Str(bytes.constData(), static_cast<std::size_t>(bytes.size()));
}

inline rust::Vec<rust::String> toRustStringVec(const QStringList& list) {
    rust::Vec<rust::String> out;
    out.reserve(static_cast<std::size_t>(list.size()));
    for (const QString& item : list) {
        const QByteArray utf8 = item.toUtf8();
        out.push_back(rust::String(utf8.constData(), static_cast<std::size_t>(utf8.size())));
    }
    return out;
}

// Shared dispatch helpers for controller actions. Each one is the
// null-checked `withActiveSession` call that used to be spelled out
// (and, for strings, re-encoded by hand) at every site: the bridge
// null check happens before any UTF-8 conversion, the converted
// bytes live until the synchronous session call returns, and the
// active-session result is propagated so callers can gate optimistic
// state updates on dispatch success exactly as before.
template <typename Call> bool dispatch(BridgeClient* bridge, const Call& call) {
    return bridge != nullptr && bridge->withActiveSession([&call](const auto& session) { call(session); });
}

template <typename Call> bool dispatchString(BridgeClient* bridge, const QString& value, const Call& call) {
    if (bridge == nullptr) {
        return false;
    }
    const QByteArray utf8 = value.toUtf8();
    return bridge->withActiveSession([&utf8, &call](const auto& session) { call(session, toRustStr(utf8)); });
}

template <typename Call> bool dispatchBool(BridgeClient* bridge, bool enabled, const Call& call) {
    return bridge != nullptr &&
           bridge->withActiveSession([enabled, &call](const auto& session) { call(session, enabled); });
}

template <typename Controller> Controller* createBridgeController(QQmlEngine* qmlEngine, QJSEngine* jsEngine) {
    Q_UNUSED(jsEngine);
    if (qmlEngine == nullptr) {
        return new Controller(nullptr);
    }
    auto* bridge =
        qmlEngine->singletonInstance<BridgeClient*>(QStringLiteral("Stremio"), QStringLiteral("BridgeClient"));
    return new Controller(bridge);
}

} // namespace stremio::qt
