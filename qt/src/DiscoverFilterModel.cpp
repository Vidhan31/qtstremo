#include "DiscoverFilterModel.h"

#include "ModelUtils.h"

#include <utility>

namespace stremio::qt {
namespace {

bool optionFieldsEqual(const DiscoverExtraOptionEntry& a, const DiscoverExtraOptionEntry& b) {
    return a.extraName == b.extraName && a.extraLabel == b.extraLabel && a.value == b.value && a.label == b.label &&
           a.selected == b.selected;
}

QVector<int> optionChangedRoles(const DiscoverExtraOptionEntry& a, const DiscoverExtraOptionEntry& b) {
    QVector<int> roles;
    if (a.extraName != b.extraName) {
        roles.append(DiscoverFilterModel::ExtraNameRole);
    }
    if (a.extraLabel != b.extraLabel) {
        roles.append(DiscoverFilterModel::ExtraLabelRole);
    }
    if (a.label != b.label) {
        roles.append(DiscoverFilterModel::LabelRole);
    }
    if (a.selected != b.selected) {
        roles.append(DiscoverFilterModel::SelectedRole);
    }
    return roles;
}

} // namespace

DiscoverFilterModel::DiscoverFilterModel(QObject* parent)
    : QAbstractListModel(parent) { }

int DiscoverFilterModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_options.size());
}

QVariant DiscoverFilterModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_options.size()) {
        return {};
    }
    const auto& opt = m_options.at(index.row());
    switch (role) {
        case ExtraNameRole:
            return opt.extraName;
        case ExtraLabelRole:
            return opt.extraLabel;
        case OptionValueRole:
            return opt.value;
        case LabelRole:
            return opt.label;
        case SelectedRole:
            return opt.selected;
        default:
            return {};
    }
}

QHash<int, QByteArray> DiscoverFilterModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {ExtraNameRole, "extraName"}, {ExtraLabelRole, "extraLabel"},   {OptionValueRole, "optionValue"},
        {LabelRole, "label"},         {SelectedRole, "optionSelected"},
    };
    return kRoleNames;
}

int DiscoverFilterModel::count() const {
    return static_cast<int>(m_options.size());
}

void DiscoverFilterModel::setOptions(QVector<DiscoverExtraOptionEntry> options) {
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
        ops, m_options, std::move(options),
        [](const DiscoverExtraOptionEntry& option) { return option.extraName + QLatin1Char('\0') + option.value; },
        optionFieldsEqual, optionChangedRoles);
    if (count() != previousCount) {
        emit countChanged();
    }
}

void DiscoverFilterModel::clear() {
    if (m_options.isEmpty()) {
        return;
    }
    beginRemoveRows(QModelIndex(), 0, static_cast<int>(m_options.size() - 1));
    m_options.clear();
    endRemoveRows();
    emit countChanged();
}

} // namespace stremio::qt
