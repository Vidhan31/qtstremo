#include "StreamListModel.h"

#include "ModelUtils.h"
#include "ThemeHelper.h"

#include <utility>

namespace stremio::qt {

namespace {

QString formatStreamDescription(const QString& raw) {
    if (raw.isEmpty()) {
        return raw;
    }
    QString out = raw;
    out.replace(QStringLiteral("\U0001F464 "), QStringLiteral("Peers "));
    out.replace(QStringLiteral("\U0001F464"), QStringLiteral("Peers "));
    out.replace(QStringLiteral("\U0001F4BE "), QStringLiteral(" \u00B7 "));
    out.replace(QStringLiteral("\U0001F4BE"), QStringLiteral(" \u00B7 "));
    out.replace(QStringLiteral("\u2699\uFE0F "), QStringLiteral(" \u00B7 "));
    out.replace(QStringLiteral("\u2699\uFE0F"), QStringLiteral(" \u00B7 "));
    out.replace(QStringLiteral("\u2699 "), QStringLiteral(" \u00B7 "));
    out.replace(QStringLiteral("\u2699"), QStringLiteral(" \u00B7 "));
    out.replace(QStringLiteral("\u2261 "), QStringLiteral(" \u00B7 "));
    out.replace(QStringLiteral("\u2261"), QStringLiteral(" \u00B7 "));
    out.replace(QStringLiteral("\n \u00B7 "), QStringLiteral("\n"));
    out.replace(QStringLiteral("  \u00B7 "), QStringLiteral(" \u00B7 "));
    out = out.trimmed();
    while (out.startsWith(QStringLiteral("\u00B7 "))) {
        out = out.mid(2).trimmed();
    }
    return out;
}

bool streamFieldsEqual(const StreamEntry& a, const StreamEntry& b) {
    return a.streamId == b.streamId && a.name == b.name && a.description == b.description && a.provider == b.provider &&
           a.thumbnailUrl == b.thumbnailUrl && a.progress == b.progress && a.score == b.score &&
           a.scoreReasons == b.scoreReasons && a.scoreSummary == b.scoreSummary && a.filtered == b.filtered &&
           a.badges == b.badges && a.canDownload == b.canDownload && a.canDownloadSeason == b.canDownloadSeason &&
           a.downloadId == b.downloadId && a.downloadStatus == b.downloadStatus &&
           a.downloadProgress == b.downloadProgress;
}

QVector<int> streamChangedRoles(const StreamEntry& a, const StreamEntry& b) {
    QVector<int> roles;
    if (a.name != b.name) {
        roles.append(StreamListModel::NameRole);
    }
    if (a.description != b.description) {
        roles.append(StreamListModel::DescriptionRole);
    }
    if (a.provider != b.provider) {
        roles.append(StreamListModel::ProviderRole);
    }
    if (a.thumbnailUrl != b.thumbnailUrl) {
        roles.append(StreamListModel::ThumbnailSourceRole);
    }
    if (a.progress != b.progress) {
        roles.append(StreamListModel::ProgressRole);
    }
    if (a.score != b.score) {
        roles.append(StreamListModel::ScoreRole);
    }
    if (a.scoreSummary != b.scoreSummary) {
        roles.append(StreamListModel::ScoreSummaryRole);
    }
    if (a.filtered != b.filtered) {
        roles.append(StreamListModel::FilteredRole);
    }
    if (a.badges != b.badges) {
        roles.append(StreamListModel::BadgesRole);
    }
    if (a.canDownload != b.canDownload) {
        roles.append(StreamListModel::CanDownloadRole);
    }
    if (a.canDownloadSeason != b.canDownloadSeason) {
        roles.append(StreamListModel::CanDownloadSeasonRole);
    }
    if (a.downloadId != b.downloadId) {
        roles.append(StreamListModel::DownloadIdRole);
    }
    if (a.downloadStatus != b.downloadStatus) {
        roles.append(StreamListModel::DownloadStatusRole);
    }
    if (a.downloadProgress != b.downloadProgress) {
        roles.append(StreamListModel::DownloadProgressRole);
    }
    return roles;
}

void precomputeDerivedFields(QVector<StreamEntry>& streams) {
    for (auto& stream : streams) {
        stream.thumbnailSource = encodeMediaImageUrl(stream.thumbnailUrl);
        stream.formattedDescription = formatStreamDescription(stream.description);
    }
}

} // namespace

StreamListModel::StreamListModel(QObject* parent)
    : QAbstractListModel(parent) { }

int StreamListModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_streams.size());
}

QVariant StreamListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_streams.size()) {
        return {};
    }
    const auto& s = m_streams.at(index.row());
    switch (role) {
        case StreamIdRole:
            return s.streamId;
        case NameRole:
            return s.name;
        case DescriptionRole:
            return s.formattedDescription;
        case ProviderRole:
            return s.provider;
        case ThumbnailSourceRole:
            return s.thumbnailSource;
        case ProgressRole:
            return static_cast<double>(s.progress);
        case ScoreRole:
            return s.score;
        case ScoreSummaryRole:
            return s.scoreSummary;
        case FilteredRole:
            return s.filtered;
        case BadgesRole:
            return QVariant::fromValue(s.badges);
        case CanDownloadRole:
            return s.canDownload;
        case CanDownloadSeasonRole:
            return s.canDownloadSeason;
        case DownloadIdRole:
            return s.downloadId;
        case DownloadStatusRole:
            return s.downloadStatus;
        case DownloadProgressRole:
            return static_cast<double>(s.downloadProgress);
        default:
            return {};
    }
}

QHash<int, QByteArray> StreamListModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {StreamIdRole, "streamId"},
        {NameRole, "name"},
        {DescriptionRole, "description"},
        {ProviderRole, "provider"},
        {ThumbnailSourceRole, "thumbnailSource"},
        {ProgressRole, "progress"},
        {ScoreRole, "score"},
        {ScoreSummaryRole, "scoreSummary"},
        {FilteredRole, "filtered"},
        {BadgesRole, "badges"},
        {CanDownloadRole, "canDownload"},
        {CanDownloadSeasonRole, "canDownloadSeason"},
        {DownloadIdRole, "downloadId"},
        {DownloadStatusRole, "downloadStatus"},
        {DownloadProgressRole, "downloadProgress"},
    };
    return kRoleNames;
}

int StreamListModel::count() const {
    return static_cast<int>(m_streams.size());
}

void StreamListModel::setStreams(QVector<StreamEntry> streams) {
    precomputeDerivedFields(streams);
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
        ops, m_streams, std::move(streams), [](const StreamEntry& stream) { return stream.streamId; },
        streamFieldsEqual, streamChangedRoles);
    if (count() != previousCount) {
        emit countChanged();
    }
}

void StreamListModel::clear() {
    if (m_streams.isEmpty()) {
        return;
    }
    beginRemoveRows(QModelIndex(), 0, static_cast<int>(m_streams.size() - 1));
    m_streams.clear();
    endRemoveRows();
    emit countChanged();
}

} // namespace stremio::qt
