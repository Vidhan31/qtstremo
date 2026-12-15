#include "BoardCatalogListModel.h"

#include "ModelUtils.h"
#include "ThemeHelper.h"

#include <QHash>

#include <utility>

namespace stremio::qt {
namespace {

QString catalogKey(const BoardCatalogEntry& entry) {
    return entry.addonBase + QLatin1Char('|') + entry.catalogType + QLatin1Char('|') + entry.catalogId;
}

bool boardCatalogFieldsEqual(const BoardCatalogEntry& a, const BoardCatalogEntry& b) {
    return a.catalogId == b.catalogId && a.name == b.name && a.catalogType == b.catalogType &&
           a.addonName == b.addonName && a.addonBase == b.addonBase && a.title == b.title && a.selected == b.selected &&
           a.selectedIndex == b.selectedIndex && a.isDefault == b.isDefault && a.loading == b.loading &&
           a.errorMessage == b.errorMessage && a.previewBackgroundUrl == b.previewBackgroundUrl &&
           a.previewLogoUrl == b.previewLogoUrl && a.previewName == b.previewName && a.previewCount == b.previewCount;
}

QVector<int> boardCatalogChangedRoles(const BoardCatalogEntry& a, const BoardCatalogEntry& b) {
    QVector<int> roles;
    if (a.name != b.name) {
        roles.append(BoardCatalogListModel::NameRole);
    }
    if (a.addonName != b.addonName) {
        roles.append(BoardCatalogListModel::AddonNameRole);
    }
    if (a.title != b.title) {
        roles.append(BoardCatalogListModel::TitleRole);
    }
    if (a.selected != b.selected) {
        roles.append(BoardCatalogListModel::SelectedRole);
    }
    if (a.selectedIndex != b.selectedIndex) {
        roles.append(BoardCatalogListModel::SelectedIndexRole);
    }
    if (a.isDefault != b.isDefault) {
        roles.append(BoardCatalogListModel::IsDefaultRole);
    }
    if (a.loading != b.loading) {
        roles.append(BoardCatalogListModel::LoadingRole);
    }
    if (a.errorMessage != b.errorMessage) {
        roles.append(BoardCatalogListModel::ErrorMessageRole);
    }
    if (a.previewBackgroundUrl != b.previewBackgroundUrl) {
        roles.append(BoardCatalogListModel::PreviewBackgroundUrlRole);
        roles.append(BoardCatalogListModel::PreviewBackgroundSourceRole);
    }
    if (a.previewLogoUrl != b.previewLogoUrl) {
        roles.append(BoardCatalogListModel::PreviewLogoUrlRole);
        roles.append(BoardCatalogListModel::PreviewLogoSourceRole);
    }
    if (a.previewName != b.previewName) {
        roles.append(BoardCatalogListModel::PreviewNameRole);
    }
    if (a.previewCount != b.previewCount) {
        roles.append(BoardCatalogListModel::PreviewCountRole);
    }
    return roles;
}

void precomputeDerivedFields(QVector<BoardCatalogEntry>& catalogs) {
    for (auto& entry : catalogs) {
        entry.previewBackgroundSource = encodeMediaImageUrl(entry.previewBackgroundUrl);
        entry.previewLogoSource = encodeMediaImageUrl(entry.previewLogoUrl);
    }
}

} // namespace

BoardCatalogListModel::BoardCatalogListModel(QObject* parent)
    : QAbstractListModel(parent) { }

int BoardCatalogListModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_catalogs.size());
}

QVariant BoardCatalogListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_catalogs.size()) {
        return {};
    }
    const auto& entry = m_catalogs.at(index.row());
    switch (role) {
        case CatalogIdRole:
            return entry.catalogId;
        case NameRole:
            return entry.name;
        case CatalogTypeRole:
            return entry.catalogType;
        case AddonNameRole:
            return entry.addonName;
        case AddonBaseRole:
            return entry.addonBase;
        case TitleRole:
            return entry.title;
        case SelectedRole:
            return entry.selected;
        case SelectedIndexRole:
            return entry.selectedIndex;
        case IsDefaultRole:
            return entry.isDefault;
        case LoadingRole:
            return entry.loading;
        case ErrorMessageRole:
            return entry.errorMessage;
        case PreviewBackgroundUrlRole:
            return entry.previewBackgroundUrl;
        case PreviewBackgroundSourceRole:
            return entry.previewBackgroundSource;
        case PreviewLogoUrlRole:
            return entry.previewLogoUrl;
        case PreviewLogoSourceRole:
            return entry.previewLogoSource;
        case PreviewNameRole:
            return entry.previewName;
        case PreviewCountRole:
            return entry.previewCount;
        default:
            return {};
    }
}

QHash<int, QByteArray> BoardCatalogListModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {CatalogIdRole, "catalogId"},
        {NameRole, "name"},
        {CatalogTypeRole, "catalogType"},
        {AddonNameRole, "addonName"},
        {AddonBaseRole, "addonBase"},
        {TitleRole, "title"},
        {SelectedRole, "selected"},
        {SelectedIndexRole, "selectedIndex"},
        {IsDefaultRole, "isDefault"},
        {LoadingRole, "loading"},
        {ErrorMessageRole, "errorMessage"},
        {PreviewBackgroundUrlRole, "previewBackgroundUrl"},
        {PreviewBackgroundSourceRole, "previewBackgroundSource"},
        {PreviewLogoUrlRole, "previewLogoUrl"},
        {PreviewLogoSourceRole, "previewLogoSource"},
        {PreviewNameRole, "previewName"},
        {PreviewCountRole, "previewCount"},
    };
    return kRoleNames;
}

int BoardCatalogListModel::count() const {
    return static_cast<int>(m_catalogs.size());
}

void BoardCatalogListModel::setCatalogs(QVector<BoardCatalogEntry> catalogs) {
    precomputeDerivedFields(catalogs);
    const int previousCount = count();
    const DiffOperations ops {
        [this](int row) { beginRemoveRows(QModelIndex(), row, row); },
        [this]() { endRemoveRows(); },
        [this](int row) { beginInsertRows(QModelIndex(), row, row); },
        [this]() { endInsertRows(); },
        [this](int source, int destination) {
            beginMoveRows(QModelIndex(), source, source, QModelIndex(), destination);
        },
        [this]() { endMoveRows(); },
        [this](int row, const QVector<int>& roles) { emit dataChanged(index(row), index(row), roles); },
    };
    applyKeyedDiff(ops, m_catalogs, std::move(catalogs), catalogKey, boardCatalogFieldsEqual, boardCatalogChangedRoles);
    if (count() != previousCount) {
        emit countChanged();
    }
}

void BoardCatalogListModel::clear() {
    if (m_catalogs.isEmpty()) {
        return;
    }
    beginRemoveRows(QModelIndex(), 0, static_cast<int>(m_catalogs.size() - 1));
    m_catalogs.clear();
    endRemoveRows();
    emit countChanged();
}

} // namespace stremio::qt
