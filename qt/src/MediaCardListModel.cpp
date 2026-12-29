#include "MediaCardListModel.h"

#include "ModelUtils.h"
#include "ThemeHelper.h"

#include <QHash>

#include <utility>

namespace stremio::qt {
namespace {

bool cardFieldsEqual(const MediaCardEntry& a, const MediaCardEntry& b) {
    return a.mediaId == b.mediaId && a.mediaType == b.mediaType && a.videoId == b.videoId && a.title == b.title &&
           a.posterUrl == b.posterUrl && a.description == b.description && a.showCheckmark == b.showCheckmark &&
           a.showProgress == b.showProgress && a.progressValue == b.progressValue && a.newVideos == b.newVideos &&
           a.canPlay == b.canPlay && a.isOfflineAvailable == b.isOfflineAvailable;
}

QVector<int> cardChangedRoles(const MediaCardEntry& a, const MediaCardEntry& b) {
    QVector<int> roles;
    if (a.mediaType != b.mediaType) {
        roles.append(MediaCardListModel::MediaTypeRole);
    }
    if (a.videoId != b.videoId) {
        roles.append(MediaCardListModel::VideoIdRole);
    }
    if (a.title != b.title) {
        roles.append(MediaCardListModel::TitleRole);
    }
    if (a.posterUrl != b.posterUrl) {
        roles.append(MediaCardListModel::PosterUrlRole);
        roles.append(MediaCardListModel::PosterSourceRole);
    }
    if (a.description != b.description) {
        roles.append(MediaCardListModel::DescriptionRole);
    }
    if (a.showCheckmark != b.showCheckmark) {
        roles.append(MediaCardListModel::ShowCheckmarkRole);
    }
    if (a.showProgress != b.showProgress) {
        roles.append(MediaCardListModel::ShowProgressRole);
    }
    if (a.progressValue != b.progressValue) {
        roles.append(MediaCardListModel::ProgressValueRole);
    }
    if (a.newVideos != b.newVideos) {
        roles.append(MediaCardListModel::NewVideosRole);
    }
    if (a.canPlay != b.canPlay) {
        roles.append(MediaCardListModel::CanPlayRole);
    }
    if (a.isOfflineAvailable != b.isOfflineAvailable) {
        roles.append(MediaCardListModel::IsOfflineAvailableRole);
    }
    return roles;
}

void precomputeDerivedFields(QVector<MediaCardEntry>& cards) {
    for (auto& card : cards) {
        card.posterSource = encodeMediaImageUrl(card.posterUrl);
    }
}

} // namespace

MediaCardListModel::MediaCardListModel(QObject* parent)
    : QAbstractListModel(parent) { }

int MediaCardListModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_cards.size());
}

QVariant MediaCardListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_cards.size()) {
        return {};
    }
    const auto& card = m_cards.at(index.row());
    switch (role) {
        case MediaIdRole:
            return card.mediaId;
        case MediaTypeRole:
            return card.mediaType;
        case VideoIdRole:
            return card.videoId;
        case TitleRole:
            return card.title;
        case PosterUrlRole:
            return card.posterUrl;
        case PosterSourceRole:
            return card.posterSource;
        case DescriptionRole:
            return card.description;
        case ShowCheckmarkRole:
            return card.showCheckmark;
        case ShowProgressRole:
            return card.showProgress;
        case ProgressValueRole:
            return static_cast<double>(card.progressValue);
        case NewVideosRole:
            return card.newVideos;
        case CanPlayRole:
            return card.canPlay;
        case IsOfflineAvailableRole:
            return card.isOfflineAvailable;
        default:
            return {};
    }
}

QHash<int, QByteArray> MediaCardListModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {MediaIdRole, "mediaId"},
        {MediaTypeRole, "mediaType"},
        {VideoIdRole, "videoId"},
        {TitleRole, "title"},
        {PosterUrlRole, "posterUrl"},
        {PosterSourceRole, "posterSource"},
        {DescriptionRole, "description"},
        {ShowCheckmarkRole, "showCheckmark"},
        {ShowProgressRole, "showProgress"},
        {ProgressValueRole, "progressValue"},
        {NewVideosRole, "newVideos"},
        {CanPlayRole, "canPlay"},
        {IsOfflineAvailableRole, "isOfflineAvailable"},
    };
    return kRoleNames;
}

int MediaCardListModel::count() const {
    return static_cast<int>(m_cards.size());
}

void MediaCardListModel::setCards(QVector<MediaCardEntry> cards) {
    precomputeDerivedFields(cards);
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
        ops, m_cards, std::move(cards), [](const MediaCardEntry& card) { return card.mediaId; }, cardFieldsEqual,
        cardChangedRoles);
    if (count() != previousCount) {
        emit countChanged();
    }
}

void MediaCardListModel::clear() {
    if (m_cards.isEmpty()) {
        return;
    }
    beginRemoveRows(QModelIndex(), 0, static_cast<int>(m_cards.size() - 1));
    m_cards.clear();
    endRemoveRows();
    emit countChanged();
}

} // namespace stremio::qt
