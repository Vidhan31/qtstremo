#include "SearchDownloadListModel.h"

#include <utility>

namespace stremio::qt {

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
    beginResetModel();
    m_items = std::move(items);
    endResetModel();
    emit countChanged();
}

void SearchDownloadListModel::clear() {
    if (m_items.isEmpty()) {
        return;
    }
    beginResetModel();
    m_items.clear();
    endResetModel();
    emit countChanged();
}

} // namespace stremio::qt
