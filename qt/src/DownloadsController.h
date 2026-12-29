#pragma once

#include "BridgeTypes.h"
#include "DownloadTitleListModel.h"

#include <QObject>
#include <QPointer>
#include <QSet>
#include <QString>
#include <QStringList>
#include <QTimer>
#include <QtQml/qqmlregistration.h>

class QJSEngine;
class QQmlEngine;

namespace stremio::qt {

class BridgeClient;

class DownloadsController : public QObject {
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

    Q_PROPERTY(bool loaded READ loaded NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool failed READ failed NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool authenticated READ authenticated NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool canAdd READ canAdd NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool serverMismatch READ serverMismatch NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool isOnline READ isOnline NOTIFY stateChanged FINAL)
    Q_PROPERTY(int activeCount READ activeCount NOTIFY activeCountChanged FINAL)
    Q_PROPERTY(double totalSpeedBytesPerSec READ totalSpeedBytesPerSec NOTIFY speedChanged FINAL)
    Q_PROPERTY(double mediaBytes READ mediaBytes NOTIFY stateChanged FINAL)
    Q_PROPERTY(double assetBytes READ assetBytes NOTIFY stateChanged FINAL)
    Q_PROPERTY(double reservedBytes READ reservedBytes NOTIFY stateChanged FINAL)
    Q_PROPERTY(double availableBytes READ availableBytes NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool availableKnown READ availableKnown NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool driveAvailable READ driveAvailable NOTIFY stateChanged FINAL)
    Q_PROPERTY(int downloadCount READ downloadCount NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool hasToast READ hasToast NOTIFY toastChanged FINAL)
    Q_PROPERTY(QString toastMessage READ toastMessage NOTIFY toastChanged FINAL)
    Q_PROPERTY(bool toastIsError READ toastIsError NOTIFY toastChanged FINAL)
    Q_PROPERTY(bool toastCanUndo READ toastCanUndo NOTIFY toastChanged FINAL)
    Q_PROPERTY(bool selectionMode READ selectionMode NOTIFY selectionChanged FINAL)
    Q_PROPERTY(int selectedCount READ selectedCount NOTIFY selectionChanged FINAL)
    Q_PROPERTY(int selectionRevision READ selectionRevision NOTIFY selectionChanged FINAL)
    Q_PROPERTY(stremio::qt::DownloadTitleListModel* titlesModel READ titlesModel CONSTANT FINAL)

public:
    explicit DownloadsController(BridgeClient* bridge, QObject* parent = nullptr);
    static DownloadsController* create(QQmlEngine* qmlEngine, QJSEngine* jsEngine);

    bool loaded() const;
    bool failed() const;
    bool authenticated() const;
    bool canAdd() const;
    bool serverMismatch() const;
    bool isOnline() const;
    int activeCount() const;
    double totalSpeedBytesPerSec() const;
    double mediaBytes() const;
    double assetBytes() const;
    double reservedBytes() const;
    double availableBytes() const;
    bool availableKnown() const;
    bool driveAvailable() const;
    int downloadCount() const;
    bool hasToast() const;
    QString toastMessage() const;
    bool toastIsError() const;
    bool toastCanUndo() const;
    bool selectionMode() const;
    int selectedCount() const;
    int selectionRevision() const;
    DownloadTitleListModel* titlesModel() const;

    Q_INVOKABLE void refresh();
    Q_INVOKABLE void pause(const QString& id);
    Q_INVOKABLE void resume(const QString& id);
    Q_INVOKABLE void remove(const QString& id);
    Q_INVOKABLE void removeMany(const QStringList& ids);
    Q_INVOKABLE void pauseAll();
    Q_INVOKABLE void resumeAll();
    Q_INVOKABLE void toggleTitle(const QString& titleKey);
    Q_INVOKABLE void retryMissingAssets(const QString& id);
    Q_INVOKABLE void play(const QString& downloadId);
    Q_INVOKABLE void switchToLocalServer();
    Q_INVOKABLE void setOnline(bool online);
    Q_INVOKABLE int activeTransferCount() const;
    Q_INVOKABLE void undoToast();
    Q_INVOKABLE void dismissToast();

    Q_INVOKABLE void toggleSelectionMode();
    Q_INVOKABLE bool isSelected(const QString& id) const;
    Q_INVOKABLE void toggleSelected(const QString& id);
    Q_INVOKABLE void selectAll();
    Q_INVOKABLE void clearSelection();
    Q_INVOKABLE void removeSelected();

    Q_INVOKABLE QString formatBytes(double bytes) const;
    Q_INVOKABLE QString formatSpeed(double bytesPerSec) const;
    Q_INVOKABLE QString queueReasonLabel(const QString& reason) const;

signals:
    void stateChanged();
    void activeCountChanged();
    void speedChanged();
    void toastChanged();
    void selectionChanged();

private:
    void handleDownloadsSynced(const DownloadsSyncState& state);
    void handleProgressUpdated(const DownloadProgressPatchEntry& patch);
    void handleToastReceived(const DownloadToastEntry& toast);
    void handleActiveCountChanged(int count);
    void handleProfileSwitchedCleanup();

    QPointer<BridgeClient> m_bridge;
    DownloadTitleListModel* m_titlesModel = nullptr;
    DownloadsSyncState m_state;
    int m_activeCount = 0;
    double m_totalSpeedBytesPerSec = 0.0;
    DownloadToastEntry m_toast;
    QTimer m_toastTimer;
    bool m_selectionMode = false;
    int m_selectionRevision = 0;
    QSet<QString> m_selectedIds;
};

} // namespace stremio::qt
