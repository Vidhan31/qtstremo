#pragma once

#include "BridgeTypes.h"

#include <QAbstractListModel>
#include <QVector>
#include <QtQml/qqmlregistration.h>

namespace stremio::qt {

class DownloadTitleListModel : public QAbstractListModel {
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("DownloadTitleListModel is owned by DownloadsController")

    Q_PROPERTY(int count READ count NOTIFY countChanged FINAL)

public:
    enum Role {
        KeyRole = Qt::UserRole + 1,
        MetaIdRole,
        MediaTypeRole,
        TitleRole,
        PosterSourceRole,
        OwnerProfileIdRole,
        IsOwnProfileRole,
        IsIndividualFilesRole,
        TotalBytesRole,
        DownloadedBytesRole,
        AggregateStatusRole,
        AggregateProgressRole,
        FinishedCountRole,
        ItemsRole,
    };
    Q_ENUM(Role)

    explicit DownloadTitleListModel(QObject* parent = nullptr);

    int rowCount(const QModelIndex& parent = QModelIndex()) const override;
    QVariant data(const QModelIndex& index, int role = Qt::DisplayRole) const override;
    QHash<int, QByteArray> roleNames() const override;

    int count() const;
    void setTitles(QVector<DownloadTitleEntry> titles);
    bool applyProgressPatch(const DownloadProgressPatchEntry& patch, double* outTotalSpeedBytesPerSec);
    const QVector<DownloadTitleEntry>& titles() const;
    void clear();

signals:
    void countChanged();

private:
    QVector<DownloadTitleEntry> m_titles;
};

} // namespace stremio::qt
