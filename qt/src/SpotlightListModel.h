#pragma once

#include "BridgeTypes.h"

#include <QAbstractListModel>
#include <QVector>
#include <QtQml/qqmlregistration.h>

namespace stremio::qt {

class SpotlightListModel final : public QAbstractListModel {
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("SpotlightListModel is owned by BoardController")

    Q_PROPERTY(int count READ count NOTIFY countChanged FINAL)

public:
    enum Role {
        MediaIdRole = Qt::UserRole + 1,
        MediaTypeRole,
        VideoIdRole,
        TitleRole,
        LogoUrlRole,
        LogoSourceRole,
        BackgroundUrlRole,
        BackgroundSourceRole,
        PosterUrlRole,
        PosterSourceRole,
        DescriptionRole,
        ReleaseInfoRole,
        RuntimeRole,
        ImdbRatingRole,
        GenresRole,
        GenresTextRole,
        InLibraryRole,
        WatchedRole,
        HasTrailerRole,
    };
    Q_ENUM(Role)

    explicit SpotlightListModel(QObject* parent = nullptr);

    int rowCount(const QModelIndex& parent = QModelIndex()) const override;
    QVariant data(const QModelIndex& index, int role = Qt::DisplayRole) const override;
    QHash<int, QByteArray> roleNames() const override;

    int count() const;
    void setItems(const QVector<SpotlightItemEntry>& items);
    void clear();

signals:
    void countChanged();

private:
    QVector<SpotlightItemEntry> m_items;
};

} // namespace stremio::qt
