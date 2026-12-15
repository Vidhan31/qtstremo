#include "SpotlightListModel.h"

#include "ModelUtils.h"
#include "ThemeHelper.h"

#include <QHash>

#include <utility>

namespace stremio::qt {
namespace {

bool spotlightFieldsEqual(const SpotlightItemEntry& a, const SpotlightItemEntry& b) {
    return a.mediaId == b.mediaId && a.mediaType == b.mediaType && a.videoId == b.videoId && a.title == b.title &&
           a.logoUrl == b.logoUrl && a.backgroundUrl == b.backgroundUrl && a.posterUrl == b.posterUrl &&
           a.description == b.description && a.releaseInfo == b.releaseInfo && a.runtime == b.runtime &&
           a.imdbRating == b.imdbRating && a.genres == b.genres && a.inLibrary == b.inLibrary &&
           a.watched == b.watched && a.hasTrailer == b.hasTrailer;
}

QVector<int> spotlightChangedRoles(const SpotlightItemEntry& a, const SpotlightItemEntry& b) {
    QVector<int> roles;
    if (a.mediaType != b.mediaType) {
        roles.append(SpotlightListModel::MediaTypeRole);
    }
    if (a.videoId != b.videoId) {
        roles.append(SpotlightListModel::VideoIdRole);
    }
    if (a.title != b.title) {
        roles.append(SpotlightListModel::TitleRole);
    }
    if (a.logoUrl != b.logoUrl) {
        roles.append(SpotlightListModel::LogoUrlRole);
        roles.append(SpotlightListModel::LogoSourceRole);
    }
    if (a.backgroundUrl != b.backgroundUrl) {
        roles.append(SpotlightListModel::BackgroundUrlRole);
        roles.append(SpotlightListModel::BackgroundSourceRole);
    }
    if (a.posterUrl != b.posterUrl) {
        roles.append(SpotlightListModel::PosterUrlRole);
        roles.append(SpotlightListModel::PosterSourceRole);
    }
    if (a.description != b.description) {
        roles.append(SpotlightListModel::DescriptionRole);
    }
    if (a.releaseInfo != b.releaseInfo) {
        roles.append(SpotlightListModel::ReleaseInfoRole);
    }
    if (a.runtime != b.runtime) {
        roles.append(SpotlightListModel::RuntimeRole);
    }
    if (a.imdbRating != b.imdbRating) {
        roles.append(SpotlightListModel::ImdbRatingRole);
    }
    if (a.genres != b.genres) {
        roles.append(SpotlightListModel::GenresRole);
        roles.append(SpotlightListModel::GenresTextRole);
    }
    if (a.inLibrary != b.inLibrary) {
        roles.append(SpotlightListModel::InLibraryRole);
    }
    if (a.watched != b.watched) {
        roles.append(SpotlightListModel::WatchedRole);
    }
    if (a.hasTrailer != b.hasTrailer) {
        roles.append(SpotlightListModel::HasTrailerRole);
    }
    return roles;
}

void precomputeDerivedFields(QVector<SpotlightItemEntry>& items) {
    for (auto& item : items) {
        item.logoSource = encodeMediaImageUrl(item.logoUrl);
        item.backgroundSource = encodeMediaImageUrl(item.backgroundUrl);
        item.posterSource = encodeMediaImageUrl(item.posterUrl);
        item.genresText = item.genres.join(QStringLiteral(", "));
    }
}

} // namespace

SpotlightListModel::SpotlightListModel(QObject* parent)
    : QAbstractListModel(parent) { }

int SpotlightListModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_items.size());
}

QVariant SpotlightListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_items.size()) {
        return {};
    }
    const auto& item = m_items.at(index.row());
    switch (role) {
        case MediaIdRole:
            return item.mediaId;
        case MediaTypeRole:
            return item.mediaType;
        case VideoIdRole:
            return item.videoId;
        case TitleRole:
            return item.title;
        case LogoUrlRole:
            return item.logoUrl;
        case LogoSourceRole:
            return item.logoSource;
        case BackgroundUrlRole:
            return item.backgroundUrl;
        case BackgroundSourceRole:
            return item.backgroundSource;
        case PosterUrlRole:
            return item.posterUrl;
        case PosterSourceRole:
            return item.posterSource;
        case DescriptionRole:
            return item.description;
        case ReleaseInfoRole:
            return item.releaseInfo;
        case RuntimeRole:
            return item.runtime;
        case ImdbRatingRole:
            return item.imdbRating;
        case GenresRole:
            return item.genres;
        case GenresTextRole:
            return item.genresText;
        case InLibraryRole:
            return item.inLibrary;
        case WatchedRole:
            return item.watched;
        case HasTrailerRole:
            return item.hasTrailer;
        default:
            return {};
    }
}

QHash<int, QByteArray> SpotlightListModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {MediaIdRole, "mediaId"},
        {MediaTypeRole, "mediaType"},
        {VideoIdRole, "videoId"},
        {TitleRole, "title"},
        {LogoUrlRole, "logoUrl"},
        {LogoSourceRole, "logoSource"},
        {BackgroundUrlRole, "backgroundUrl"},
        {BackgroundSourceRole, "backgroundSource"},
        {PosterUrlRole, "posterUrl"},
        {PosterSourceRole, "posterSource"},
        {DescriptionRole, "description"},
        {ReleaseInfoRole, "releaseInfo"},
        {RuntimeRole, "runtime"},
        {ImdbRatingRole, "imdbRating"},
        {GenresRole, "genres"},
        {GenresTextRole, "genresText"},
        {InLibraryRole, "inLibrary"},
        {WatchedRole, "watched"},
        {HasTrailerRole, "hasTrailer"},
    };
    return kRoleNames;
}

int SpotlightListModel::count() const {
    return static_cast<int>(m_items.size());
}

void SpotlightListModel::setItems(QVector<SpotlightItemEntry> items) {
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
        ops, m_items, std::move(items), [](const SpotlightItemEntry& item) { return item.mediaId; },
        spotlightFieldsEqual, spotlightChangedRoles);
    if (count() != previousCount) {
        emit countChanged();
    }
}

void SpotlightListModel::clear() {
    if (m_items.isEmpty()) {
        return;
    }
    beginRemoveRows(QModelIndex(), 0, static_cast<int>(m_items.size() - 1));
    m_items.clear();
    endRemoveRows();
    emit countChanged();
}

} // namespace stremio::qt
