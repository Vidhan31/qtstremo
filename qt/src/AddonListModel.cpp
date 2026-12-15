#include "AddonListModel.h"

#include "ModelUtils.h"
#include "ThemeHelper.h"

#include <utility>

namespace stremio::qt {

namespace {

bool addonEntriesEqual(const AddonItemEntry& lhs, const AddonItemEntry& rhs) {
    return lhs.id == rhs.id && lhs.name == rhs.name && lhs.version == rhs.version &&
           lhs.description == rhs.description && lhs.logoUrl == rhs.logoUrl && lhs.isInstalled == rhs.isInstalled &&
           lhs.transportUrl == rhs.transportUrl && lhs.configurationUrl == rhs.configurationUrl &&
           lhs.typesLabel == rhs.typesLabel && lhs.configurable == rhs.configurable &&
           lhs.configurationRequired == rhs.configurationRequired && lhs.supportsMovie == rhs.supportsMovie &&
           lhs.supportsSeries == rhs.supportsSeries && lhs.supportsAnime == rhs.supportsAnime &&
           lhs.supportsTv == rhs.supportsTv && lhs.adult == rhs.adult && lhs.p2p == rhs.p2p &&
           lhs.official == rhs.official && lhs.protectedAddon == rhs.protectedAddon;
}

QVector<int> addonChangedRoles(const AddonItemEntry& a, const AddonItemEntry& b) {
    QVector<int> roles;
    if (a.name != b.name) {
        roles.append(AddonListModel::NameRole);
    }
    if (a.version != b.version) {
        roles.append(AddonListModel::VersionRole);
    }
    if (a.description != b.description) {
        roles.append(AddonListModel::DescriptionRole);
    }
    if (a.logoUrl != b.logoUrl) {
        roles.append(AddonListModel::LogoUrlRole);
        roles.append(AddonListModel::LogoSourceRole);
    }
    if (a.isInstalled != b.isInstalled) {
        roles.append(AddonListModel::IsInstalledRole);
    }
    if (a.transportUrl != b.transportUrl) {
        roles.append(AddonListModel::TransportUrlRole);
    }
    if (a.configurationUrl != b.configurationUrl) {
        roles.append(AddonListModel::ConfigurationUrlRole);
    }
    if (a.typesLabel != b.typesLabel) {
        roles.append(AddonListModel::TypesLabelRole);
    }
    if (a.configurable != b.configurable) {
        roles.append(AddonListModel::ConfigurableRole);
    }
    if (a.configurationRequired != b.configurationRequired) {
        roles.append(AddonListModel::ConfigurationRequiredRole);
    }
    if (a.supportsMovie != b.supportsMovie) {
        roles.append(AddonListModel::SupportsMovieRole);
    }
    if (a.supportsSeries != b.supportsSeries) {
        roles.append(AddonListModel::SupportsSeriesRole);
    }
    if (a.supportsAnime != b.supportsAnime) {
        roles.append(AddonListModel::SupportsAnimeRole);
    }
    if (a.supportsTv != b.supportsTv) {
        roles.append(AddonListModel::SupportsTvRole);
    }
    if (a.adult != b.adult) {
        roles.append(AddonListModel::AdultRole);
    }
    if (a.p2p != b.p2p) {
        roles.append(AddonListModel::P2pRole);
    }
    if (a.official != b.official) {
        roles.append(AddonListModel::OfficialRole);
    }
    if (a.protectedAddon != b.protectedAddon) {
        roles.append(AddonListModel::ProtectedAddonRole);
    }
    return roles;
}

void precomputeDerivedFields(QVector<AddonItemEntry>& items) {
    for (auto& item : items) {
        item.logoSource = encodeMediaImageUrl(item.logoUrl);
    }
}

} // namespace

AddonListModel::AddonListModel(QObject* parent)
    : QAbstractListModel(parent) { }

int AddonListModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_items.size());
}

QVariant AddonListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_items.size()) {
        return {};
    }
    const auto& item = m_items.at(index.row());
    switch (role) {
        case AddonIdRole:
            return item.id;
        case NameRole:
            return item.name;
        case VersionRole:
            return item.version;
        case DescriptionRole:
            return item.description;
        case LogoUrlRole:
            return item.logoUrl;
        case LogoSourceRole:
            return item.logoSource;
        case IsInstalledRole:
            return item.isInstalled;
        case TransportUrlRole:
            return item.transportUrl;
        case ConfigurationUrlRole:
            return item.configurationUrl;
        case TypesLabelRole:
            return item.typesLabel;
        case ConfigurableRole:
            return item.configurable;
        case ConfigurationRequiredRole:
            return item.configurationRequired;
        case SupportsMovieRole:
            return item.supportsMovie;
        case SupportsSeriesRole:
            return item.supportsSeries;
        case SupportsAnimeRole:
            return item.supportsAnime;
        case SupportsTvRole:
            return item.supportsTv;
        case AdultRole:
            return item.adult;
        case P2pRole:
            return item.p2p;
        case OfficialRole:
            return item.official;
        case ProtectedAddonRole:
            return item.protectedAddon;
        default:
            return {};
    }
}

QHash<int, QByteArray> AddonListModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {AddonIdRole, "addonId"},
        {NameRole, "name"},
        {VersionRole, "version"},
        {DescriptionRole, "description"},
        {LogoUrlRole, "logoUrl"},
        {LogoSourceRole, "logoSource"},
        {IsInstalledRole, "isInstalled"},
        {TransportUrlRole, "transportUrl"},
        {ConfigurationUrlRole, "configurationUrl"},
        {TypesLabelRole, "typesLabel"},
        {ConfigurableRole, "configurable"},
        {ConfigurationRequiredRole, "configurationRequired"},
        {SupportsMovieRole, "supportsMovie"},
        {SupportsSeriesRole, "supportsSeries"},
        {SupportsAnimeRole, "supportsAnime"},
        {SupportsTvRole, "supportsTv"},
        {AdultRole, "adult"},
        {P2pRole, "p2p"},
        {OfficialRole, "official"},
        {ProtectedAddonRole, "protectedAddon"},
    };
    return kRoleNames;
}

int AddonListModel::count() const {
    return static_cast<int>(m_items.size());
}

void AddonListModel::setItems(QVector<AddonItemEntry> items) {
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
        ops, m_items, std::move(items), [](const AddonItemEntry& item) { return item.id; }, addonEntriesEqual,
        addonChangedRoles);
    if (count() != previousCount) {
        emit countChanged();
    }
}

void AddonListModel::clear() {
    if (m_items.isEmpty()) {
        return;
    }
    beginRemoveRows(QModelIndex(), 0, static_cast<int>(m_items.size() - 1));
    m_items.clear();
    endRemoveRows();
    emit countChanged();
}

} // namespace stremio::qt
