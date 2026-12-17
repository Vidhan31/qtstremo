#include "CalendarItemListModel.h"

#include "ModelUtils.h"
#include "ThemeHelper.h"

#include <utility>

namespace stremio::qt {
namespace {

bool calendarItemFieldsEqual(const CalendarMediaItemEntry& a, const CalendarMediaItemEntry& b) {
    return a.metaId == b.metaId && a.mediaType == b.mediaType && a.videoId == b.videoId && a.title == b.title &&
           a.episodeTitle == b.episodeTitle && a.season == b.season && a.episode == b.episode &&
           a.posterUrl == b.posterUrl;
}

QVector<int> calendarItemChangedRoles(const CalendarMediaItemEntry& a, const CalendarMediaItemEntry& b) {
    QVector<int> roles;
    if (a.metaId != b.metaId) {
        roles.append(CalendarItemListModel::MetaIdRole);
    }
    if (a.mediaType != b.mediaType) {
        roles.append(CalendarItemListModel::MediaTypeRole);
    }
    if (a.videoId != b.videoId) {
        roles.append(CalendarItemListModel::VideoIdRole);
    }
    if (a.title != b.title) {
        roles.append(CalendarItemListModel::TitleRole);
    }
    if (a.episodeTitle != b.episodeTitle) {
        roles.append(CalendarItemListModel::EpisodeTitleRole);
    }
    if (a.season != b.season) {
        roles.append(CalendarItemListModel::SeasonRole);
    }
    if (a.episode != b.episode) {
        roles.append(CalendarItemListModel::EpisodeRole);
    }
    if (a.posterUrl != b.posterUrl) {
        roles.append(CalendarItemListModel::PosterUrlRole);
        roles.append(CalendarItemListModel::PosterSourceRole);
    }
    return roles;
}

void precomputeDerivedFields(QVector<CalendarMediaItemEntry>& items) {
    for (auto& item : items) {
        item.posterSource = encodeMediaImageUrl(item.posterUrl);
    }
}

} // namespace

CalendarItemListModel::CalendarItemListModel(QObject* parent)
    : QAbstractListModel(parent) { }

int CalendarItemListModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_items.size());
}

QVariant CalendarItemListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_items.size()) {
        return {};
    }
    const auto& item = m_items.at(index.row());
    switch (role) {
        case MetaIdRole:
            return item.metaId;
        case MediaTypeRole:
            return item.mediaType;
        case VideoIdRole:
            return item.videoId;
        case TitleRole:
            return item.title;
        case EpisodeTitleRole:
            return item.episodeTitle;
        case SeasonRole:
            return item.season;
        case EpisodeRole:
            return item.episode;
        case PosterUrlRole:
            return item.posterUrl;
        case PosterSourceRole:
            return item.posterSource;
        default:
            return {};
    }
}

QHash<int, QByteArray> CalendarItemListModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {MetaIdRole, "metaId"},   {MediaTypeRole, "mediaType"},       {VideoIdRole, "videoId"},
        {TitleRole, "title"},     {EpisodeTitleRole, "episodeTitle"}, {SeasonRole, "season"},
        {EpisodeRole, "episode"}, {PosterUrlRole, "posterUrl"},       {PosterSourceRole, "posterSource"},
    };
    return kRoleNames;
}

int CalendarItemListModel::count() const {
    return static_cast<int>(m_items.size());
}

void CalendarItemListModel::setItems(QVector<CalendarMediaItemEntry> items) {
    precomputeDerivedFields(items);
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
    applyKeyedDiff(
        ops, m_items, std::move(items),
        [](const CalendarMediaItemEntry& item) { return item.videoId.isEmpty() ? item.metaId : item.videoId; },
        calendarItemFieldsEqual, calendarItemChangedRoles);
    if (previousCount != count()) {
        emit countChanged();
    }
}

void CalendarItemListModel::clear() {
    if (m_items.isEmpty()) {
        return;
    }
    beginRemoveRows(QModelIndex(), 0, static_cast<int>(m_items.size() - 1));
    m_items.clear();
    endRemoveRows();
    emit countChanged();
}

} // namespace stremio::qt
