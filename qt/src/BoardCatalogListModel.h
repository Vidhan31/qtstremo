#pragma once

#include "BridgeTypes.h"

#include <QAbstractListModel>
#include <QVector>
#include <QtQml/qqmlregistration.h>

namespace stremio::qt {

class BoardCatalogListModel final : public QAbstractListModel {
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("BoardCatalogListModel is owned by SettingsController")

    Q_PROPERTY(int count READ count NOTIFY countChanged FINAL)

public:
    enum Role {
        CatalogIdRole = Qt::UserRole + 1,
        NameRole,
        CatalogTypeRole,
        AddonNameRole,
        AddonBaseRole,
        TitleRole,
        SelectedRole,
        SelectedIndexRole,
        IsDefaultRole,
        LoadingRole,
        ErrorMessageRole,
        PreviewBackgroundUrlRole,
        PreviewBackgroundSourceRole,
        PreviewLogoUrlRole,
        PreviewLogoSourceRole,
        PreviewNameRole,
        PreviewCountRole,
    };
    Q_ENUM(Role)

    explicit BoardCatalogListModel(QObject* parent = nullptr);

    int rowCount(const QModelIndex& parent = QModelIndex()) const override;
    QVariant data(const QModelIndex& index, int role = Qt::DisplayRole) const override;
    QHash<int, QByteArray> roleNames() const override;

    int count() const;
    void setCatalogs(const QVector<BoardCatalogEntry>& catalogs);
    void clear();

signals:
    void countChanged();

private:
    QVector<BoardCatalogEntry> m_catalogs;
};

} // namespace stremio::qt
