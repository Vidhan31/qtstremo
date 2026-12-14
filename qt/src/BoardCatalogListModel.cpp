#include "BoardCatalogListModel.h"

#include "ThemeHelper.h"

#include <QHash>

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
        case PreviewBackgroundSourceRole: {
            if (entry.previewBackgroundSourceFor != entry.previewBackgroundUrl) {
                entry.previewBackgroundSourceFor = entry.previewBackgroundUrl;
                entry.previewBackgroundSource = encodeMediaImageUrl(entry.previewBackgroundUrl);
            }
            return entry.previewBackgroundSource;
        }
        case PreviewLogoUrlRole:
            return entry.previewLogoUrl;
        case PreviewLogoSourceRole: {
            if (entry.previewLogoSourceFor != entry.previewLogoUrl) {
                entry.previewLogoSourceFor = entry.previewLogoUrl;
                entry.previewLogoSource = encodeMediaImageUrl(entry.previewLogoUrl);
            }
            return entry.previewLogoSource;
        }
        case PreviewNameRole:
            return entry.previewName;
        case PreviewCountRole:
            return entry.previewCount;
        default:
            return {};
    }
}

QHash<int, QByteArray> BoardCatalogListModel::roleNames() const {
    return {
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
}

int BoardCatalogListModel::count() const {
    return static_cast<int>(m_catalogs.size());
}

void BoardCatalogListModel::setCatalogs(const QVector<BoardCatalogEntry>& catalogs) {
    const int previousCount = count();

    QHash<QString, int> wantedCounts;
    wantedCounts.reserve(catalogs.size());
    for (const auto& entry : catalogs) {
        wantedCounts[catalogKey(entry)] += 1;
    }
    for (qsizetype i = m_catalogs.size() - 1; i >= 0; --i) {
        const QString existingKey = catalogKey(m_catalogs.at(static_cast<int>(i)));
        auto wanted = wantedCounts.find(existingKey);
        if (wanted != wantedCounts.end() && wanted.value() > 0) {
            wanted.value() -= 1;
        } else {
            beginRemoveRows(QModelIndex(), static_cast<int>(i), static_cast<int>(i));
            m_catalogs.removeAt(static_cast<int>(i));
            endRemoveRows();
        }
    }

    for (qsizetype target = 0; target < catalogs.size(); ++target) {
        const auto& desired = catalogs.at(target);
        const QString desiredKey = catalogKey(desired);
        const int pos = static_cast<int>(target);
        if (pos < m_catalogs.size() && catalogKey(m_catalogs.at(pos)) == desiredKey) {
            if (!boardCatalogFieldsEqual(m_catalogs.at(pos), desired)) {
                m_catalogs[pos] = desired;
                emit dataChanged(index(pos), index(pos));
            }
            continue;
        }
        int existing = -1;
        for (qsizetype i = target + 1; i < m_catalogs.size(); ++i) {
            if (catalogKey(m_catalogs.at(static_cast<int>(i))) == desiredKey) {
                existing = static_cast<int>(i);
                break;
            }
        }
        if (existing >= 0) {
            beginMoveRows(QModelIndex(), existing, existing, QModelIndex(), pos);
            const BoardCatalogEntry moved = m_catalogs.takeAt(existing);
            m_catalogs.insert(pos, moved);
            endMoveRows();
            if (!boardCatalogFieldsEqual(m_catalogs.at(pos), desired)) {
                m_catalogs[pos] = desired;
                emit dataChanged(index(pos), index(pos));
            }
        } else {
            beginInsertRows(QModelIndex(), pos, pos);
            m_catalogs.insert(pos, desired);
            endInsertRows();
        }
    }

    while (m_catalogs.size() > catalogs.size()) {
        const int last = static_cast<int>(m_catalogs.size() - 1);
        beginRemoveRows(QModelIndex(), last, last);
        m_catalogs.removeAt(last);
        endRemoveRows();
    }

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
