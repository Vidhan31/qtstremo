#include "SearchDownloadListModel.h"

#include "ModelUtils.h"

#include <utility>

namespace stremio::qt {
namespace {

bool searchDownloadFieldsEqual(const SearchDownloadEntry& a, const SearchDownloadEntry& b) {
    return a.downloadId == b.downloadId && a.metaId == b.metaId && a.mediaType == b.mediaType &&
           a.videoId == b.videoId && a.title == b.title && a.subtitle == b.subtitle && a.posterUrl == b.posterUrl &&
           a.posterSource == b.posterSource && a.status == b.status;
}

QVector<int> searchDownloadChangedRoles(const SearchDownloadEntry& a, const SearchDownloadEntry& b) {
    QVector<int> roles;
    if (a.metaId != b.metaId) {
        roles.append(SearchDownloadListModel::MetaIdRole);
    }
    if (a.mediaType != b.mediaType) {
        roles.append(SearchDownloadListModel::MediaTypeRole);
    }
    if (a.videoId != b.videoId) {
        roles.append(SearchDownloadListModel::VideoIdRole);
    }
    if (a.title != b.title) {
        roles.append(SearchDownloadListModel::TitleRole);
    }
    if (a.subtitle != b.subtitle) {
        roles.append(SearchDownloadListModel::SubtitleRole);
    }
    if (a.posterUrl != b.posterUrl || a.posterSource != b.posterSource) {
        roles.append(SearchDownloadListModel::PosterSourceRole);
    }
    if (a.status != b.status) {
        roles.append(SearchDownloadListModel::StatusRole);
    }
    return roles;
}

} // namespace

SearchDownloadListModel::SearchDownloadListModel(QObject* parent)
    : QAbstractListModel(parent) { }

int SearchDownloadListModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_items.size());
}

QVariant SearchDownloadListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_items.size()) {
        return {};
    }
    const auto& item = m_items.at(index.row());
    switch (role) {
        case DownloadIdRole:
            return item.downloadId;
        case MetaIdRole:
            return item.metaId;
        case MediaTypeRole:
            return item.mediaType;
        case VideoIdRole:
            return item.videoId;
        case TitleRole:
            return item.title;
        case SubtitleRole:
            return item.subtitle;
        case PosterSourceRole:
            return item.posterSource;
        case StatusRole:
            return item.status;
        default:
            return {};
    }
}

QHash<int, QByteArray> SearchDownloadListModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {DownloadIdRole, "downloadId"},     {MetaIdRole, "metaId"}, {MediaTypeRole, "mediaType"},
        {VideoIdRole, "videoId"},           {TitleRole, "title"},   {SubtitleRole, "subtitle"},
        {PosterSourceRole, "posterSource"}, {StatusRole, "status"},
    };
    return kRoleNames;
}

int SearchDownloadListModel::count() const {
    return static_cast<int>(m_items.size());
}

void SearchDownloadListModel::setItems(QVector<SearchDownloadEntry> items) {
    const int previousCount = static_cast<int>(m_items.size());
    const DiffOperations ops {
        .beginRemoveRow = [this](int row) { beginRemoveRows(QModelIndex(), row, row); },
        .endRemoveRows = [this]() { endRemoveRows(); },
        .beginInsertRow = [this](int row) { beginInsertRows(QModelIndex(), row, row); },
        .endInsertRows = [this]() { endInsertRows(); },
        .beginMoveRow =
            [this](int from, int to) {
                const int dest = to > from ? to + 1 : to;
                beginMoveRows(QModelIndex(), from, from, QModelIndex(), dest);
            },
        .endMoveRows = [this]() { endMoveRows(); },
        .dataChanged =
            [this](int row, const QVector<int>& roles) {
                const QModelIndex idx = index(row);
                emit dataChanged(idx, idx, roles);
            },
    };
    applyKeyedDiff(
        ops, m_items, std::move(items), [](const SearchDownloadEntry& entry) { return entry.downloadId; },
        searchDownloadFieldsEqual, searchDownloadChangedRoles);
    if (static_cast<int>(m_items.size()) != previousCount) {
        emit countChanged();
    }
}

void SearchDownloadListModel::clear() {
    if (m_items.isEmpty()) {
        return;
    }
    const int last = static_cast<int>(m_items.size()) - 1;
    beginRemoveRows(QModelIndex(), 0, last);
    m_items.clear();
    endRemoveRows();
    emit countChanged();
}

} // namespace stremio::qt
