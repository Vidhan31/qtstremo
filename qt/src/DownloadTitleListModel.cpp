#include "DownloadTitleListModel.h"

#include "ModelUtils.h"

#include <algorithm>
#include <utility>

namespace stremio::qt {

namespace {

int statusPriority(const QString& status) {
    if (status == QLatin1String("running")) {
        return 3;
    }
    if (status == QLatin1String("error")) {
        return 2;
    }
    if (status == QLatin1String("paused")) {
        return 1;
    }
    return 0;
}

void recomputeTitleAggregates(DownloadTitleEntry& title) {
    double totalSum = 0.0;
    double downloadedSum = 0.0;
    double unfinishedTotal = 0.0;
    double unfinishedDownloaded = 0.0;
    int finishedCount = 0;
    int bestPriority = -1;
    QString bestStatus = QStringLiteral("finished");
    bool hasUnfinished = false;

    for (const auto& item : title.items.entries) {
        totalSum += item.totalBytes;
        downloadedSum += item.downloadedBytes;
        if (item.status == QLatin1String("finished")) {
            ++finishedCount;
            continue;
        }
        hasUnfinished = true;
        if (item.totalBytes > 0.0) {
            unfinishedTotal += item.totalBytes;
            unfinishedDownloaded += std::min(item.downloadedBytes, item.totalBytes);
        }
        const int prio = statusPriority(item.status);
        if (prio > bestPriority) {
            bestPriority = prio;
            bestStatus = item.status;
        }
    }

    title.totalBytes = totalSum;
    title.downloadedBytes = downloadedSum;
    title.finishedCount = finishedCount;
    if (!hasUnfinished) {
        title.aggregateStatus = QStringLiteral("finished");
        title.aggregateProgress = 100.0;
    } else {
        title.aggregateStatus = bestStatus;
        if (unfinishedTotal > 0.0) {
            title.aggregateProgress = std::clamp((unfinishedDownloaded / unfinishedTotal) * 100.0, 0.0, 100.0);
        } else {
            double progressSum = 0.0;
            int unfinishedCount = 0;
            for (const auto& item : title.items.entries) {
                if (item.status != QLatin1String("finished")) {
                    progressSum += item.progress;
                    ++unfinishedCount;
                }
            }
            title.aggregateProgress =
                unfinishedCount > 0 ? std::clamp(progressSum / static_cast<double>(unfinishedCount), 0.0, 100.0) : 0.0;
        }
    }
}

bool titleFieldsEqual(const DownloadTitleEntry& a, const DownloadTitleEntry& b) {
    return a.key == b.key && a.metaId == b.metaId && a.mediaType == b.mediaType && a.title == b.title &&
           a.posterUrl == b.posterUrl && a.ownerProfileId == b.ownerProfileId && a.isOwnProfile == b.isOwnProfile &&
           a.isIndividualFiles == b.isIndividualFiles && a.totalBytes == b.totalBytes &&
           a.downloadedBytes == b.downloadedBytes && a.aggregateStatus == b.aggregateStatus &&
           a.aggregateProgress == b.aggregateProgress && a.finishedCount == b.finishedCount && a.items == b.items;
}

QVector<int> titleChangedRoles(const DownloadTitleEntry& a, const DownloadTitleEntry& b) {
    QVector<int> roles;
    if (a.metaId != b.metaId) {
        roles.append(DownloadTitleListModel::MetaIdRole);
    }
    if (a.mediaType != b.mediaType) {
        roles.append(DownloadTitleListModel::MediaTypeRole);
    }
    if (a.title != b.title) {
        roles.append(DownloadTitleListModel::TitleRole);
    }
    if (a.posterUrl != b.posterUrl) {
        roles.append(DownloadTitleListModel::PosterSourceRole);
    }
    if (a.ownerProfileId != b.ownerProfileId) {
        roles.append(DownloadTitleListModel::OwnerProfileIdRole);
    }
    if (a.isOwnProfile != b.isOwnProfile) {
        roles.append(DownloadTitleListModel::IsOwnProfileRole);
    }
    if (a.isIndividualFiles != b.isIndividualFiles) {
        roles.append(DownloadTitleListModel::IsIndividualFilesRole);
    }
    if (a.totalBytes != b.totalBytes) {
        roles.append(DownloadTitleListModel::TotalBytesRole);
    }
    if (a.downloadedBytes != b.downloadedBytes) {
        roles.append(DownloadTitleListModel::DownloadedBytesRole);
    }
    if (a.aggregateStatus != b.aggregateStatus) {
        roles.append(DownloadTitleListModel::AggregateStatusRole);
    }
    if (a.aggregateProgress != b.aggregateProgress) {
        roles.append(DownloadTitleListModel::AggregateProgressRole);
    }
    if (a.finishedCount != b.finishedCount) {
        roles.append(DownloadTitleListModel::FinishedCountRole);
    }
    if (a.items != b.items) {
        roles.append(DownloadTitleListModel::ItemsRole);
    }
    return roles;
}

} // namespace

DownloadTitleListModel::DownloadTitleListModel(QObject* parent)
    : QAbstractListModel(parent) { }

int DownloadTitleListModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_titles.size());
}

QVariant DownloadTitleListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_titles.size()) {
        return {};
    }
    const auto& title = m_titles.at(index.row());
    switch (role) {
        case KeyRole:
            return title.key;
        case MetaIdRole:
            return title.metaId;
        case MediaTypeRole:
            return title.mediaType;
        case TitleRole:
            return title.title;
        case PosterSourceRole:
            return title.posterSource;
        case OwnerProfileIdRole:
            return title.ownerProfileId;
        case IsOwnProfileRole:
            return title.isOwnProfile;
        case IsIndividualFilesRole:
            return title.isIndividualFiles;
        case TotalBytesRole:
            return title.totalBytes;
        case DownloadedBytesRole:
            return title.downloadedBytes;
        case AggregateStatusRole:
            return title.aggregateStatus;
        case AggregateProgressRole:
            return title.aggregateProgress;
        case FinishedCountRole:
            return title.finishedCount;
        case ItemsRole:
            return QVariant::fromValue(title.items);
        default:
            return {};
    }
}

QHash<int, QByteArray> DownloadTitleListModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {KeyRole, "titleKey"},
        {MetaIdRole, "metaId"},
        {MediaTypeRole, "mediaType"},
        {TitleRole, "title"},
        {PosterSourceRole, "posterSource"},
        {OwnerProfileIdRole, "ownerProfileId"},
        {IsOwnProfileRole, "isOwnProfile"},
        {IsIndividualFilesRole, "isIndividualFiles"},
        {TotalBytesRole, "totalBytes"},
        {DownloadedBytesRole, "downloadedBytes"},
        {AggregateStatusRole, "aggregateStatus"},
        {AggregateProgressRole, "aggregateProgress"},
        {FinishedCountRole, "finishedCount"},
        {ItemsRole, "items"},
    };
    return kRoleNames;
}

int DownloadTitleListModel::count() const {
    return static_cast<int>(m_titles.size());
}

void DownloadTitleListModel::setTitles(QVector<DownloadTitleEntry> titles) {
    const int previousCount = static_cast<int>(m_titles.size());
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
        ops, m_titles, std::move(titles), [](const DownloadTitleEntry& entry) { return entry.key; }, titleFieldsEqual,
        titleChangedRoles);
    if (static_cast<int>(m_titles.size()) != previousCount) {
        emit countChanged();
    }
}

bool DownloadTitleListModel::applyProgressPatch(const DownloadProgressPatchEntry& patch,
                                                double* outTotalSpeedBytesPerSec) {
    bool updated = false;
    double totalSpeed = 0.0;
    for (int row = 0; row < m_titles.size(); ++row) {
        auto& title = m_titles[row];
        bool rowChanged = false;
        for (auto& item : title.items.entries) {
            if (item.id == patch.id) {
                item.status = patch.status;
                item.queueReason = patch.queueReason;
                item.progress = std::clamp(patch.progress, 0.0, 100.0);
                item.downloadedBytes = patch.downloadedBytes;
                item.totalBytes = patch.totalBytes;
                item.speedBytesPerSec = patch.speedBytesPerSec;
                rowChanged = true;
                updated = true;
            }
            if (item.status == QLatin1String("running")) {
                totalSpeed += item.speedBytesPerSec;
            }
        }
        if (rowChanged) {
            recomputeTitleAggregates(title);
            const QModelIndex idx = index(row);
            emit dataChanged(idx, idx,
                             {TotalBytesRole, DownloadedBytesRole, AggregateStatusRole, AggregateProgressRole,
                              FinishedCountRole, ItemsRole});
        }
    }
    if (outTotalSpeedBytesPerSec != nullptr) {
        *outTotalSpeedBytesPerSec = totalSpeed;
    }
    return updated;
}

const QVector<DownloadTitleEntry>& DownloadTitleListModel::titles() const {
    return m_titles;
}

void DownloadTitleListModel::clear() {
    if (m_titles.isEmpty()) {
        return;
    }
    const int last = static_cast<int>(m_titles.size()) - 1;
    beginRemoveRows(QModelIndex(), 0, last);
    m_titles.clear();
    endRemoveRows();
    emit countChanged();
}

} // namespace stremio::qt
