#include "EpisodeListModel.h"

#include "ModelUtils.h"
#include "ThemeHelper.h"

#include <utility>

namespace stremio::qt {
namespace {

bool episodeFieldsEqual(const EpisodeEntry& a, const EpisodeEntry& b) {
    return a.episodeId == b.episodeId && a.title == b.title && a.released == b.released &&
           a.thumbnailUrl == b.thumbnailUrl && a.season == b.season && a.episodeNum == b.episodeNum &&
           a.isUpcoming == b.isUpcoming && a.isWatched == b.isWatched && a.isScheduled == b.isScheduled &&
           a.progress == b.progress && a.canPlay == b.canPlay;
}

QVector<int> episodeChangedRoles(const EpisodeEntry& a, const EpisodeEntry& b) {
    QVector<int> roles;
    if (a.title != b.title) {
        roles.append(EpisodeListModel::TitleRole);
    }
    if (a.released != b.released) {
        roles.append(EpisodeListModel::ReleasedRole);
    }
    if (a.thumbnailUrl != b.thumbnailUrl) {
        roles.append(EpisodeListModel::ThumbnailSourceRole);
    }
    if (a.season != b.season) {
        roles.append(EpisodeListModel::SeasonRole);
    }
    if (a.episodeNum != b.episodeNum) {
        roles.append(EpisodeListModel::EpisodeNumRole);
    }
    if (a.isUpcoming != b.isUpcoming) {
        roles.append(EpisodeListModel::IsUpcomingRole);
    }
    if (a.isWatched != b.isWatched) {
        roles.append(EpisodeListModel::IsWatchedRole);
    }
    if (a.isScheduled != b.isScheduled) {
        roles.append(EpisodeListModel::IsScheduledRole);
    }
    if (a.progress != b.progress) {
        roles.append(EpisodeListModel::ProgressRole);
    }
    if (a.canPlay != b.canPlay) {
        roles.append(EpisodeListModel::CanPlayRole);
    }
    return roles;
}

void precomputeDerivedFields(QVector<EpisodeEntry>& episodes) {
    for (auto& episode : episodes) {
        episode.thumbnailSource = encodeMediaImageUrl(episode.thumbnailUrl);
    }
}

} // namespace

EpisodeListModel::EpisodeListModel(QObject* parent)
    : QAbstractListModel(parent) { }

int EpisodeListModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_episodes.size());
}

QVariant EpisodeListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_episodes.size()) {
        return {};
    }
    const auto& ep = m_episodes.at(index.row());
    switch (role) {
        case EpisodeIdRole:
            return ep.episodeId;
        case TitleRole:
            return ep.title;
        case ReleasedRole:
            return ep.released;
        case ThumbnailSourceRole:
            return ep.thumbnailSource;
        case SeasonRole:
            return ep.season;
        case EpisodeNumRole:
            return ep.episodeNum;
        case IsUpcomingRole:
            return ep.isUpcoming;
        case IsWatchedRole:
            return ep.isWatched;
        case IsScheduledRole:
            return ep.isScheduled;
        case ProgressRole:
            return static_cast<double>(ep.progress);
        case CanPlayRole:
            return ep.canPlay;
        default:
            return {};
    }
}

QHash<int, QByteArray> EpisodeListModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {EpisodeIdRole, "episodeId"},     {TitleRole, "title"},
        {ReleasedRole, "released"},       {ThumbnailSourceRole, "thumbnailSource"},
        {SeasonRole, "season"},           {EpisodeNumRole, "episodeNum"},
        {IsUpcomingRole, "isUpcoming"},   {IsWatchedRole, "isWatched"},
        {IsScheduledRole, "isScheduled"}, {ProgressRole, "progress"},
        {CanPlayRole, "canPlay"},
    };
    return kRoleNames;
}

int EpisodeListModel::count() const {
    return static_cast<int>(m_episodes.size());
}

void EpisodeListModel::setEpisodes(QVector<EpisodeEntry> episodes) {
    precomputeDerivedFields(episodes);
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
        ops, m_episodes, std::move(episodes), [](const EpisodeEntry& episode) { return episode.episodeId; },
        episodeFieldsEqual, episodeChangedRoles);
    if (count() != previousCount) {
        emit countChanged();
    }
}

void EpisodeListModel::clear() {
    if (m_episodes.isEmpty()) {
        return;
    }
    beginRemoveRows(QModelIndex(), 0, static_cast<int>(m_episodes.size() - 1));
    m_episodes.clear();
    endRemoveRows();
    emit countChanged();
}

} // namespace stremio::qt
