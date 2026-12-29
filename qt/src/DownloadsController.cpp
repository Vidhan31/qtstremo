#include "DownloadsController.h"

#include "BridgeClient.h"
#include "ControllerUtils.h"
#include "qt_bridge_cxx/lib.h"

#include <QByteArray>

#include <algorithm>

namespace stremio::qt {

DownloadsController::DownloadsController(BridgeClient* bridge, QObject* parent)
    : QObject(parent)
    , m_bridge(bridge)
    , m_titlesModel(new DownloadTitleListModel(this)) {
    m_toastTimer.setSingleShot(true);
    connect(&m_toastTimer, &QTimer::timeout, this, &DownloadsController::dismissToast);

    if (m_bridge != nullptr) {
        connect(m_bridge, &BridgeClient::downloadsSynced, this, &DownloadsController::handleDownloadsSynced);
        connect(m_bridge, &BridgeClient::downloadProgressUpdated, this, &DownloadsController::handleProgressUpdated);
        connect(m_bridge, &BridgeClient::downloadToastReceived, this, &DownloadsController::handleToastReceived);
        connect(m_bridge, &BridgeClient::downloadsActiveCountChanged, this,
                &DownloadsController::handleActiveCountChanged);
        connect(m_bridge, &BridgeClient::profileSwitchedCleanup, this,
                &DownloadsController::handleProfileSwitchedCleanup);
        m_bridge->replayDownloadsState();
    }
}

DownloadsController* DownloadsController::create(QQmlEngine* qmlEngine, QJSEngine* jsEngine) {
    return createBridgeController<DownloadsController>(qmlEngine, jsEngine);
}

bool DownloadsController::loaded() const {
    return m_state.loaded;
}

bool DownloadsController::failed() const {
    return m_state.failed;
}

bool DownloadsController::authenticated() const {
    return m_state.authenticated;
}

bool DownloadsController::canAdd() const {
    return m_state.canAdd;
}

bool DownloadsController::serverMismatch() const {
    return m_state.serverMismatch;
}

bool DownloadsController::isOnline() const {
    return m_state.isOnline;
}

int DownloadsController::activeCount() const {
    return m_activeCount;
}

double DownloadsController::totalSpeedBytesPerSec() const {
    return m_totalSpeedBytesPerSec;
}

double DownloadsController::mediaBytes() const {
    return m_state.diskUsage.mediaBytes;
}

double DownloadsController::assetBytes() const {
    return m_state.diskUsage.assetBytes;
}

double DownloadsController::reservedBytes() const {
    return m_state.diskUsage.reservedBytes;
}

double DownloadsController::availableBytes() const {
    return m_state.diskUsage.availableBytes;
}

bool DownloadsController::availableKnown() const {
    return m_state.diskUsage.availableKnown;
}

bool DownloadsController::driveAvailable() const {
    return m_state.diskUsage.driveAvailable;
}

int DownloadsController::downloadCount() const {
    return m_state.diskUsage.downloadCount;
}

bool DownloadsController::hasToast() const {
    return !m_toast.message.isEmpty();
}

QString DownloadsController::toastMessage() const {
    return m_toast.message;
}

bool DownloadsController::toastIsError() const {
    return m_toast.isError;
}

bool DownloadsController::toastCanUndo() const {
    return !m_toast.undoIds.isEmpty();
}

bool DownloadsController::selectionMode() const {
    return m_selectionMode;
}

int DownloadsController::selectedCount() const {
    return static_cast<int>(m_selectedIds.size());
}

int DownloadsController::selectionRevision() const {
    return m_selectionRevision;
}

DownloadTitleListModel* DownloadsController::titlesModel() const {
    return m_titlesModel;
}

void DownloadsController::refresh() {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([](const auto& session) { session.downloads_refresh(); });
}

void DownloadsController::pause(const QString& id) {
    if (m_bridge.isNull() || id.isEmpty()) {
        return;
    }
    const QByteArray utf8 = id.toUtf8();
    m_bridge->withActiveSession([&utf8](const auto& session) { session.downloads_pause(toRustStr(utf8)); });
}

void DownloadsController::resume(const QString& id) {
    if (m_bridge.isNull() || id.isEmpty()) {
        return;
    }
    const QByteArray utf8 = id.toUtf8();
    m_bridge->withActiveSession([&utf8](const auto& session) { session.downloads_resume(toRustStr(utf8)); });
}

void DownloadsController::remove(const QString& id) {
    if (m_bridge.isNull() || id.isEmpty()) {
        return;
    }
    const QByteArray utf8 = id.toUtf8();
    m_bridge->withActiveSession([&utf8](const auto& session) { session.downloads_remove(toRustStr(utf8)); });
}

void DownloadsController::removeMany(const QStringList& ids) {
    if (m_bridge.isNull() || ids.isEmpty()) {
        return;
    }
    rust::Vec<rust::String> converted;
    converted.reserve(static_cast<std::size_t>(ids.size()));
    for (const auto& id : ids) {
        if (!id.isEmpty()) {
            const QByteArray utf8 = id.toUtf8();
            converted.push_back(rust::String(utf8.constData(), static_cast<std::size_t>(utf8.size())));
        }
    }
    if (converted.empty()) {
        return;
    }
    m_bridge->withActiveSession(
        [converted = std::move(converted)](const auto& session) { session.downloads_remove_many(converted); });
}

void DownloadsController::pauseAll() {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([](const auto& session) { session.downloads_pause_all(); });
}

void DownloadsController::resumeAll() {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([](const auto& session) { session.downloads_resume_all(); });
}

void DownloadsController::toggleTitle(const QString& titleKey) {
    if (m_bridge.isNull() || titleKey.isEmpty()) {
        return;
    }
    for (const auto& title : m_titlesModel->titles()) {
        if (title.key != titleKey) {
            continue;
        }
        const QString targetStatus = title.aggregateStatus;
        for (const auto& item : title.items.entries) {
            if (item.status != targetStatus) {
                continue;
            }
            if (targetStatus == QLatin1String("running")) {
                pause(item.id);
            } else if (targetStatus == QLatin1String("paused") || targetStatus == QLatin1String("error")) {
                resume(item.id);
            }
        }
        break;
    }
}

void DownloadsController::retryMissingAssets(const QString& id) {
    if (m_bridge.isNull() || id.isEmpty()) {
        return;
    }
    const QByteArray utf8 = id.toUtf8();
    m_bridge->withActiveSession(
        [&utf8](const auto& session) { session.downloads_retry_missing_assets(toRustStr(utf8)); });
}

void DownloadsController::play(const QString& downloadId) {
    if (m_bridge.isNull() || downloadId.isEmpty()) {
        return;
    }
    const QByteArray utf8 = downloadId.toUtf8();
    m_bridge->withActiveSession([&utf8](const auto& session) { session.downloads_play(toRustStr(utf8)); });
}

void DownloadsController::switchToLocalServer() {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([](const auto& session) { session.downloads_switch_to_local_server(); });
}

void DownloadsController::setOnline(bool online) {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([online](const auto& session) { session.downloads_set_online(online); });
}

int DownloadsController::activeTransferCount() const {
    if (m_bridge.isNull()) {
        return 0;
    }
    int count = m_activeCount;
    m_bridge->withActiveSession(
        [&count](const auto& session) { count = static_cast<int>(session.downloads_active_count()); });
    return count;
}

void DownloadsController::undoToast() {
    if (m_toast.undoIds.isEmpty()) {
        dismissToast();
        return;
    }
    const QStringList ids = m_toast.undoIds;
    dismissToast();
    removeMany(ids);
}

void DownloadsController::dismissToast() {
    m_toastTimer.stop();
    if (m_toast.message.isEmpty() && m_toast.undoIds.isEmpty()) {
        return;
    }
    m_toast = DownloadToastEntry {};
    emit toastChanged();
}

void DownloadsController::toggleSelectionMode() {
    m_selectionMode = !m_selectionMode;
    if (!m_selectionMode) {
        m_selectedIds.clear();
    }
    ++m_selectionRevision;
    emit selectionChanged();
}

bool DownloadsController::isSelected(const QString& id) const {
    return m_selectedIds.contains(id);
}

void DownloadsController::toggleSelected(const QString& id) {
    if (id.isEmpty()) {
        return;
    }
    if (m_selectedIds.contains(id)) {
        m_selectedIds.remove(id);
    } else {
        m_selectedIds.insert(id);
    }
    ++m_selectionRevision;
    emit selectionChanged();
}

void DownloadsController::selectAll() {
    m_selectedIds.clear();
    for (const auto& title : m_titlesModel->titles()) {
        for (const auto& item : title.items.entries) {
            m_selectedIds.insert(item.id);
        }
    }
    ++m_selectionRevision;
    emit selectionChanged();
}

void DownloadsController::clearSelection() {
    if (m_selectedIds.isEmpty()) {
        return;
    }
    m_selectedIds.clear();
    ++m_selectionRevision;
    emit selectionChanged();
}

void DownloadsController::removeSelected() {
    if (m_selectedIds.isEmpty()) {
        return;
    }
    const QStringList ids = m_selectedIds.values();
    m_selectedIds.clear();
    m_selectionMode = false;
    ++m_selectionRevision;
    emit selectionChanged();
    removeMany(ids);
}

QString DownloadsController::formatBytes(double bytes) const {
    if (bytes <= 0.0) {
        return QStringLiteral("0 B");
    }
    static constexpr double kUnit = 1024.0;
    if (bytes < kUnit) {
        return QStringLiteral("%1 B").arg(static_cast<qint64>(bytes));
    }
    if (bytes < kUnit * kUnit) {
        return QStringLiteral("%1 KB").arg(bytes / kUnit, 0, 'f', 1);
    }
    if (bytes < kUnit * kUnit * kUnit) {
        return QStringLiteral("%1 MB").arg(bytes / (kUnit * kUnit), 0, 'f', 1);
    }
    return QStringLiteral("%1 GB").arg(bytes / (kUnit * kUnit * kUnit), 0, 'f', 2);
}

QString DownloadsController::formatSpeed(double bytesPerSec) const {
    if (bytesPerSec <= 0.0) {
        return {};
    }
    return QStringLiteral("%1/s").arg(formatBytes(bytesPerSec));
}

QString DownloadsController::queueReasonLabel(const QString& reason) const {
    if (reason == QLatin1String("waitingForPlayback")) {
        return tr("Waiting for playback");
    }
    if (reason == QLatin1String("waitingForSlot")) {
        return tr("Queued");
    }
    if (reason == QLatin1String("waitingForPackTurn")) {
        return tr("Waiting for earlier episode");
    }
    if (reason == QLatin1String("pausedByUser")) {
        return tr("Paused");
    }
    if (reason == QLatin1String("pausedForSleep")) {
        return tr("Paused for sleep");
    }
    if (reason == QLatin1String("pausedForShutdown")) {
        return tr("Paused on exit");
    }
    if (reason == QLatin1String("driveUnavailable")) {
        return tr("Drive unavailable");
    }
    if (reason == QLatin1String("fileMissing")) {
        return tr("File missing");
    }
    if (reason == QLatin1String("removalDeferred")) {
        return tr("Removing after playback");
    }
    return {};
}

void DownloadsController::handleDownloadsSynced(const DownloadsSyncState& state) {
    m_state = state;
    m_titlesModel->setTitles(state.titles);

    QSet<QString> liveIds;
    for (const auto& title : m_titlesModel->titles()) {
        for (const auto& item : title.items.entries) {
            liveIds.insert(item.id);
        }
    }
    const qsizetype prevSelectedCount = m_selectedIds.size();
    m_selectedIds.intersect(liveIds);
    const bool selectionPruned = m_selectedIds.size() != prevSelectedCount;

    if (m_activeCount != state.activeCount) {
        m_activeCount = state.activeCount;
        emit activeCountChanged();
    }
    if (m_totalSpeedBytesPerSec != state.totalSpeedBytesPerSec) {
        m_totalSpeedBytesPerSec = state.totalSpeedBytesPerSec;
        emit speedChanged();
    }
    if (selectionPruned) {
        ++m_selectionRevision;
        emit selectionChanged();
    }
    emit stateChanged();
}

void DownloadsController::handleProgressUpdated(const DownloadProgressPatchEntry& patch) {
    double totalSpeed = 0.0;
    if (m_titlesModel->applyProgressPatch(patch, &totalSpeed)) {
        if (m_totalSpeedBytesPerSec != totalSpeed) {
            m_totalSpeedBytesPerSec = totalSpeed;
            emit speedChanged();
        }
    }
}

void DownloadsController::handleToastReceived(const DownloadToastEntry& toast) {
    m_toast = toast;
    emit toastChanged();
    const int timeoutMs = toast.undoTimeoutMs > 0 ? toast.undoTimeoutMs : (toast.isError ? 7000 : 5000);
    m_toastTimer.start(timeoutMs);
}

void DownloadsController::handleActiveCountChanged(int count) {
    if (m_activeCount != count) {
        m_activeCount = count;
        emit activeCountChanged();
    }
}

void DownloadsController::handleProfileSwitchedCleanup() {
    m_state = DownloadsSyncState {};
    m_titlesModel->clear();
    m_activeCount = 0;
    m_totalSpeedBytesPerSec = 0.0;
    m_selectionMode = false;
    ++m_selectionRevision;
    m_selectedIds.clear();
    dismissToast();
    emit stateChanged();
    emit activeCountChanged();
    emit speedChanged();
    emit selectionChanged();
}

} // namespace stremio::qt
