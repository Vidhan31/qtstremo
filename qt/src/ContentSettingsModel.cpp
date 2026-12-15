#include "ContentSettingsModel.h"

#include <algorithm>

namespace stremio::qt {
namespace {

bool entriesEqual(const ContentSettingsItemEntry& a, const ContentSettingsItemEntry& b) {
    return a.key == b.key && a.group == b.group && a.position == b.position && a.visible == b.visible &&
           a.customTitle == b.customTitle && a.defaultTitle == b.defaultTitle && a.effectiveTitle == b.effectiveTitle &&
           a.addonName == b.addonName && a.catalogType == b.catalogType && a.catalogId == b.catalogId &&
           a.transportUrl == b.transportUrl;
}

QVector<int> entriesChangedRoles(const ContentSettingsItemEntry& a, const ContentSettingsItemEntry& b) {
    QVector<int> roles;
    if (a.group != b.group) {
        roles.append(ContentSettingsModel::GroupRole);
    }
    if (a.position != b.position) {
        roles.append(ContentSettingsModel::PositionRole);
    }
    if (a.visible != b.visible) {
        roles.append(ContentSettingsModel::VisibleRole);
    }
    if (a.customTitle != b.customTitle) {
        roles.append(ContentSettingsModel::CustomTitleRole);
        roles.append(ContentSettingsModel::HasCustomTitleRole);
    }
    if (a.defaultTitle != b.defaultTitle) {
        roles.append(ContentSettingsModel::DefaultTitleRole);
    }
    if (a.effectiveTitle != b.effectiveTitle) {
        roles.append(ContentSettingsModel::EffectiveTitleRole);
    }
    if (a.addonName != b.addonName) {
        roles.append(ContentSettingsModel::AddonNameRole);
    }
    if (a.catalogType != b.catalogType) {
        roles.append(ContentSettingsModel::CatalogTypeRole);
    }
    if (a.catalogId != b.catalogId) {
        roles.append(ContentSettingsModel::CatalogIdRole);
    }
    if (a.transportUrl != b.transportUrl) {
        roles.append(ContentSettingsModel::TransportUrlRole);
    }
    return roles;
}

int indexOfKey(const QVector<ContentSettingsItemEntry>& items, const QString& key) {
    for (int i = 0; i < items.size(); ++i) {
        if (items.at(i).key == key) {
            return i;
        }
    }
    return -1;
}

bool matchesSearch(const ContentSettingsItemEntry& item, const QString& needle) {
    return item.effectiveTitle.contains(needle, Qt::CaseInsensitive) ||
           item.defaultTitle.contains(needle, Qt::CaseInsensitive) ||
           item.customTitle.contains(needle, Qt::CaseInsensitive) ||
           item.addonName.contains(needle, Qt::CaseInsensitive) ||
           item.catalogType.contains(needle, Qt::CaseInsensitive) ||
           item.catalogId.contains(needle, Qt::CaseInsensitive);
}

} // namespace

ContentSettingsModel::ContentSettingsModel(QObject* parent)
    : QAbstractListModel(parent) { }

int ContentSettingsModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_visibleItems.size());
}

QVariant ContentSettingsModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_visibleItems.size()) {
        return {};
    }
    const auto& item = m_visibleItems.at(index.row());
    const bool movesDisabled = searchActive();
    switch (role) {
        case KeyRole:
            return item.key;
        case GroupRole:
            return item.group;
        case PositionRole:
            return item.position;
        case VisibleRole:
            return item.visible;
        case CustomTitleRole:
            return item.customTitle;
        case DefaultTitleRole:
            return item.defaultTitle;
        case EffectiveTitleRole:
            return item.effectiveTitle;
        case AddonNameRole:
            return item.addonName;
        case CatalogTypeRole:
            return item.catalogType;
        case CatalogIdRole:
            return item.catalogId;
        case TransportUrlRole:
            return item.transportUrl;
        case CanMoveUpRole:
            return !movesDisabled && index.row() > 0;
        case CanMoveDownRole:
            return !movesDisabled && index.row() < m_visibleItems.size() - 1;
        case HasCustomTitleRole:
            return !item.customTitle.isEmpty();
        default:
            return {};
    }
}

QHash<int, QByteArray> ContentSettingsModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {KeyRole, "key"},
        {GroupRole, "group"},
        {PositionRole, "position"},
        {VisibleRole, "itemVisible"},
        {CustomTitleRole, "customTitle"},
        {DefaultTitleRole, "defaultTitle"},
        {EffectiveTitleRole, "effectiveTitle"},
        {AddonNameRole, "addonName"},
        {CatalogTypeRole, "catalogType"},
        {CatalogIdRole, "catalogId"},
        {TransportUrlRole, "transportUrl"},
        {CanMoveUpRole, "canMoveUp"},
        {CanMoveDownRole, "canMoveDown"},
        {HasCustomTitleRole, "hasCustomTitle"},
    };
    return kRoleNames;
}

int ContentSettingsModel::count() const {
    return static_cast<int>(m_visibleItems.size());
}

void ContentSettingsModel::setGroupItems(const QVector<ContentSettingsItemEntry>& items) {
    m_groupItems = items;
    rebuildVisible();
}

void ContentSettingsModel::setSearchQuery(const QString& query) {
    if (m_searchQuery == query) {
        return;
    }
    m_searchQuery = query;
    rebuildVisible();
}

void ContentSettingsModel::clear() {
    m_groupItems.clear();
    m_searchQuery.clear();
    applyVisibleItems({}, true);
}

bool ContentSettingsModel::searchActive() const {
    return !m_searchQuery.trimmed().isEmpty();
}

void ContentSettingsModel::rebuildVisible() {
    QVector<ContentSettingsItemEntry> next;
    const QString needle = m_searchQuery.trimmed();
    if (needle.isEmpty()) {
        next = m_groupItems;
    } else {
        next.reserve(m_groupItems.size());
        for (const auto& item : m_groupItems) {
            if (matchesSearch(item, needle)) {
                next.append(item);
            }
        }
    }
    const bool moveContextChanged = searchActive() != m_searchActiveApplied;
    m_searchActiveApplied = searchActive();
    applyVisibleItems(next, moveContextChanged);
}

// Keyed diff of the visible rows. Removals run back-to-front, reorders use
// beginMoveRows, insertions run front-to-back, and only rows whose field
// values actually changed emit dataChanged — except on structural changes,
// where every row is dirtied because the derived move roles depend on the
// final index and list size. The model is never reset, so scroll position
// and delegate focus survive rapid Move Up / toggle interactions from a
// customization dialog.
void ContentSettingsModel::applyVisibleItems(const QVector<ContentSettingsItemEntry>& nextInput,
                                             bool moveContextChanged) {
    // Dedupe by key (first occurrence wins). The diff below assumes keys are
    // unique: with a repeated key the insert loop would skip the second copy
    // and the final comparison loop would then read past the end of
    // m_visibleItems. Keys are unique in practice; this keeps a bad snapshot
    // from becoming an out-of-bounds read.
    QVector<ContentSettingsItemEntry> next;
    next.reserve(nextInput.size());
    QSet<QString> seenKeys;
    for (const auto& item : nextInput) {
        if (!seenKeys.contains(item.key)) {
            seenKeys.insert(item.key);
            next.append(item);
        }
    }

    const int previousCount = count();
    QHash<int, QVector<int>> dirtyRoles;
    const auto markDirty = [&dirtyRoles](int row, const QVector<int>& roles) {
        QVector<int>& existing = dirtyRoles[row];
        for (const int role : roles) {
            if (!existing.contains(role)) {
                existing.append(role);
            }
        }
    };
    bool structuralChange = false;

    for (int i = m_visibleItems.size() - 1; i >= 0; --i) {
        if (indexOfKey(next, m_visibleItems.at(i).key) >= 0) {
            continue;
        }
        beginRemoveRows(QModelIndex(), i, i);
        m_visibleItems.removeAt(i);
        endRemoveRows();
        structuralChange = true;
    }

    // Selection-sort style moves over the surviving keys: each moved row
    // lands at its final index immediately and never moves again.
    QVector<QString> commonTarget;
    commonTarget.reserve(next.size());
    for (const auto& item : next) {
        if (indexOfKey(m_visibleItems, item.key) >= 0) {
            commonTarget.append(item.key);
        }
    }
    for (int i = 0; i < commonTarget.size(); ++i) {
        const int current = indexOfKey(m_visibleItems, commonTarget.at(i));
        if (current <= i) {
            continue;
        }
        if (beginMoveRows(QModelIndex(), current, current, QModelIndex(), i)) {
            const ContentSettingsItemEntry moved = m_visibleItems.takeAt(current);
            m_visibleItems.insert(i, moved);
            endMoveRows();
            markDirty(i, {ContentSettingsModel::CanMoveUpRole, ContentSettingsModel::CanMoveDownRole});
            structuralChange = true;
        }
    }

    for (int i = 0; i < next.size(); ++i) {
        if (indexOfKey(m_visibleItems, next.at(i).key) >= 0) {
            continue;
        }
        beginInsertRows(QModelIndex(), i, i);
        m_visibleItems.insert(i, next.at(i));
        endInsertRows();
        structuralChange = true;
    }

    for (int i = 0; i < next.size(); ++i) {
        if (!entriesEqual(m_visibleItems.at(i), next.at(i))) {
            markDirty(i, entriesChangedRoles(m_visibleItems.at(i), next.at(i)));
            m_visibleItems[i] = next.at(i);
        }
    }

    if (moveContextChanged || structuralChange) {
        // canMoveUp/canMoveDown depend on a row's final index and the
        // list size, so any structural change can flip them for rows
        // far from the edges too (e.g. two insertions at the front move
        // the previous first row to index 2). Dirty every row's move
        // roles so delegates re-read them; non-structural updates above
        // keep the field-level dirty tracking.
        for (int i = 0; i < m_visibleItems.size(); ++i) {
            markDirty(i, {ContentSettingsModel::CanMoveUpRole, ContentSettingsModel::CanMoveDownRole});
        }
    }

    QList<int> sortedDirty = dirtyRoles.keys();
    std::sort(sortedDirty.begin(), sortedDirty.end());
    for (const int row : sortedDirty) {
        if (row >= 0 && row < m_visibleItems.size()) {
            const QVector<int> roles = dirtyRoles.value(row);
            if (roles.isEmpty()) {
                emit dataChanged(index(row), index(row));
            } else {
                emit dataChanged(index(row), index(row), roles);
            }
        }
    }

    if (count() != previousCount) {
        emit countChanged();
    }
}

} // namespace stremio::qt
