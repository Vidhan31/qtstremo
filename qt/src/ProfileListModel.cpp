#include "ProfileListModel.h"

#include "ModelUtils.h"
#include "ThemeHelper.h"

#include <utility>

namespace stremio::qt {
namespace {

bool profileFieldsEqual(const ProfileEntry& a, const ProfileEntry& b) {
    return a.id == b.id && a.name == b.name && a.hasPin == b.hasPin && a.canManageAddons == b.canManageAddons &&
           a.locked == b.locked && a.avatar == b.avatar && a.gravatar == b.gravatar && a.isMaster == b.isMaster &&
           a.selected == b.selected;
}

QVector<int> profileChangedRoles(const ProfileEntry& a, const ProfileEntry& b) {
    QVector<int> roles;
    if (a.name != b.name) {
        roles.append(ProfileListModel::NameRole);
        roles.append(ProfileListModel::AvatarLetterRole);
    }
    if (a.hasPin != b.hasPin) {
        roles.append(ProfileListModel::HasPinRole);
    }
    if (a.canManageAddons != b.canManageAddons) {
        roles.append(ProfileListModel::CanManageAddonsRole);
    }
    if (a.locked != b.locked) {
        roles.append(ProfileListModel::LockedRole);
    }
    if (a.avatar != b.avatar) {
        roles.append(ProfileListModel::AvatarRole);
        roles.append(ProfileListModel::AvatarSourceRole);
    }
    if (a.gravatar != b.gravatar) {
        roles.append(ProfileListModel::GravatarRole);
        roles.append(ProfileListModel::AvatarSourceRole);
    }
    if (a.isMaster != b.isMaster) {
        roles.append(ProfileListModel::IsMasterRole);
    }
    if (a.selected != b.selected) {
        roles.append(ProfileListModel::SelectedRole);
    }
    return roles;
}

void precomputeDerivedFields(QVector<ProfileEntry>& profiles) {
    for (auto& profile : profiles) {
        profile.avatarSource = profileAvatarImageSource(profile.gravatar, profile.avatar);
    }
}

} // namespace

ProfileListModel::ProfileListModel(QObject* parent)
    : QAbstractListModel(parent) { }

int ProfileListModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_profiles.size());
}

QVariant ProfileListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_profiles.size()) {
        return {};
    }
    const auto& profile = m_profiles.at(index.row());
    switch (role) {
        case ProfileIdRole:
            return profile.id;
        case NameRole:
            return profile.name;
        case AvatarLetterRole:
            return profile.name.left(1).toUpper();
        case HasPinRole:
            return profile.hasPin;
        case CanManageAddonsRole:
            return profile.canManageAddons;
        case LockedRole:
            return profile.locked;
        case AvatarRole:
            return profile.avatar;
        case GravatarRole:
            return profile.gravatar;
        case AvatarSourceRole:
            return profile.avatarSource;
        case IsMasterRole:
            return profile.isMaster;
        case SelectedRole:
            return profile.selected;
        default:
            return {};
    }
}

QHash<int, QByteArray> ProfileListModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {ProfileIdRole, "profileId"},
        {NameRole, "name"},
        {AvatarLetterRole, "avatarLetter"},
        {HasPinRole, "hasPin"},
        {CanManageAddonsRole, "canManageAddons"},
        {LockedRole, "locked"},
        {AvatarRole, "avatar"},
        {GravatarRole, "gravatar"},
        {AvatarSourceRole, "avatarSource"},
        {IsMasterRole, "isMaster"},
        {SelectedRole, "selected"},
    };
    return kRoleNames;
}

int ProfileListModel::count() const {
    return static_cast<int>(m_profiles.size());
}

void ProfileListModel::setProfiles(QVector<ProfileEntry> profiles) {
    precomputeDerivedFields(profiles);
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
        ops, m_profiles, std::move(profiles), [](const ProfileEntry& profile) { return profile.id; },
        profileFieldsEqual, profileChangedRoles);
    if (count() != previousCount) {
        emit countChanged();
    }
}

} // namespace stremio::qt
