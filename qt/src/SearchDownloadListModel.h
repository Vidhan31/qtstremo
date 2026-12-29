#pragma once

#include "BridgeTypes.h"

#include <QAbstractListModel>
#include <QVector>
#include <QtQml/qqmlregistration.h>

namespace stremio::qt {

class SearchDownloadListModel : public QAbstractListModel {
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("SearchDownloadListModel is owned by SearchController")

    Q_PROPERTY(int count READ count NOTIFY countChanged FINAL)

public:
    enum Role {
        DownloadIdRole = Qt::UserRole + 1,
        MetaIdRole,
        MediaTypeRole,
        VideoIdRole,
        TitleRole,
        SubtitleRole,
        PosterSourceRole,
        StatusRole,
    };
    Q_ENUM(Role)

    explicit SearchDownloadListModel(QObject* parent = nullptr);

    int rowCount(const QModelIndex& parent = QModelIndex()) const override;
    QVariant data(const QModelIndex& index, int role = Qt::DisplayRole) const override;
    QHash<int, QByteArray> roleNames() const override;

    int count() const;
    void setItems(QVector<SearchDownloadEntry> items);
    void clear();

signals:
    void countChanged();

private:
    QVector<SearchDownloadEntry> m_items;
};

} // namespace stremio::qt
