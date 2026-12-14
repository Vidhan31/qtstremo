#include "SpotlightListModel.h"

#include "ThemeHelper.h"

#include <QHash>

namespace stremio::qt {
namespace {

bool spotlightFieldsEqual(const SpotlightItemEntry& a, const SpotlightItemEntry& b) {
    return a.mediaId == b.mediaId && a.mediaType == b.mediaType && a.videoId == b.videoId && a.title == b.title &&
           a.logoUrl == b.logoUrl && a.backgroundUrl == b.backgroundUrl && a.posterUrl == b.posterUrl &&
           a.description == b.description && a.releaseInfo == b.releaseInfo && a.runtime == b.runtime &&
           a.imdbRating == b.imdbRating && a.genres == b.genres && a.inLibrary == b.inLibrary &&
           a.watched == b.watched && a.hasTrailer == b.hasTrailer;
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
        case LogoSourceRole: {
            if (item.logoSourceFor != item.logoUrl) {
                item.logoSourceFor = item.logoUrl;
                item.logoSource = encodeMediaImageUrl(item.logoUrl);
            }
            return item.logoSource;
        }
        case BackgroundUrlRole:
            return item.backgroundUrl;
        case BackgroundSourceRole: {
            if (item.backgroundSourceFor != item.backgroundUrl) {
                item.backgroundSourceFor = item.backgroundUrl;
                item.backgroundSource = encodeMediaImageUrl(item.backgroundUrl);
            }
            return item.backgroundSource;
        }
        case PosterUrlRole:
            return item.posterUrl;
        case PosterSourceRole: {
            if (item.posterSourceFor != item.posterUrl) {
                item.posterSourceFor = item.posterUrl;
                item.posterSource = encodeMediaImageUrl(item.posterUrl);
            }
            return item.posterSource;
        }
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
        case GenresTextRole: {
            if (item.genresTextFor != item.genres) {
                item.genresTextFor = item.genres;
                item.genresText = item.genres.join(QStringLiteral(", "));
            }
            return item.genresText;
        }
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
    return {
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
}

int SpotlightListModel::count() const {
    return static_cast<int>(m_items.size());
}

void SpotlightListModel::setItems(const QVector<SpotlightItemEntry>& items) {
    const int previousCount = count();

    QHash<QString, int> wantedCounts;
    wantedCounts.reserve(items.size());
    for (const auto& item : items) {
        wantedCounts[item.mediaId] += 1;
    }
    for (qsizetype i = m_items.size() - 1; i >= 0; --i) {
        const QString& existingId = m_items.at(static_cast<int>(i)).mediaId;
        auto wanted = wantedCounts.find(existingId);
        if (wanted != wantedCounts.end() && wanted.value() > 0) {
            wanted.value() -= 1;
        } else {
            beginRemoveRows(QModelIndex(), static_cast<int>(i), static_cast<int>(i));
            m_items.removeAt(static_cast<int>(i));
            endRemoveRows();
        }
    }

    for (qsizetype target = 0; target < items.size(); ++target) {
        const auto& desired = items.at(target);
        const int pos = static_cast<int>(target);
        if (pos < m_items.size() && m_items.at(pos).mediaId == desired.mediaId) {
            if (!spotlightFieldsEqual(m_items.at(pos), desired)) {
                m_items[pos] = desired;
                emit dataChanged(index(pos), index(pos));
            }
            continue;
        }
        int existing = -1;
        for (qsizetype i = target + 1; i < m_items.size(); ++i) {
            if (m_items.at(static_cast<int>(i)).mediaId == desired.mediaId) {
                existing = static_cast<int>(i);
                break;
            }
        }
        if (existing >= 0) {
            beginMoveRows(QModelIndex(), existing, existing, QModelIndex(), pos);
            const SpotlightItemEntry moved = m_items.takeAt(existing);
            m_items.insert(pos, moved);
            endMoveRows();
            if (!spotlightFieldsEqual(m_items.at(pos), desired)) {
                m_items[pos] = desired;
                emit dataChanged(index(pos), index(pos));
            }
        } else {
            beginInsertRows(QModelIndex(), pos, pos);
            m_items.insert(pos, desired);
            endInsertRows();
        }
    }

    while (m_items.size() > items.size()) {
        const int last = static_cast<int>(m_items.size() - 1);
        beginRemoveRows(QModelIndex(), last, last);
        m_items.removeAt(last);
        endRemoveRows();
    }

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
