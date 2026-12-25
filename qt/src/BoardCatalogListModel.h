#pragma once

#include "BridgeTypes.h"

#include <QAbstractListModel>
#include <QVector>
#include <QtQml/qqmlregistration.h>

namespace stremio::qt {

class BoardCatalogListModel : public QAbstractListModel {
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
    void setCatalogs(QVector<BoardCatalogEntry> catalogs);
    void clear();

    Q_INVOKABLE QList<int> selectedRows() const;
    Q_INVOKABLE QStringList groupKeys(const QString& query) const;
    Q_INVOKABLE QList<int> rowsForGroup(const QString& groupKey, const QString& query) const;
    Q_INVOKABLE QString addonNameForGroup(const QString& groupKey) const;
    Q_INVOKABLE int countMatching(const QString& query) const;

    Q_INVOKABLE QString catalogIdAt(int row) const;
    Q_INVOKABLE QString catalogTypeAt(int row) const;
    Q_INVOKABLE QString addonNameAt(int row) const;
    Q_INVOKABLE QString addonBaseAt(int row) const;
    Q_INVOKABLE QString displayTitleAt(int row) const;
    Q_INVOKABLE bool selectedAt(int row) const;
    Q_INVOKABLE int selectedIndexAt(int row) const;
    Q_INVOKABLE bool isDefaultAt(int row) const;
    Q_INVOKABLE bool loadingAt(int row) const;
    Q_INVOKABLE QString errorMessageAt(int row) const;
    Q_INVOKABLE QString previewBackgroundSourceAt(int row) const;
    Q_INVOKABLE QString previewLogoSourceAt(int row) const;
    Q_INVOKABLE int previewCountAt(int row) const;

signals:
    void countChanged();

private:
    QVector<BoardCatalogEntry> m_catalogs;
};

} // namespace stremio::qt
