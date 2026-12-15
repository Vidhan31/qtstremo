#include "SearchSuggestionModel.h"

#include "ModelUtils.h"
#include "ThemeHelper.h"

#include <utility>

namespace stremio::qt {
namespace {

bool suggestionFieldsEqual(const SearchSuggestionEntry& a, const SearchSuggestionEntry& b) {
    return a.mediaId == b.mediaId && a.mediaType == b.mediaType && a.title == b.title &&
           a.releaseInfo == b.releaseInfo && a.posterUrl == b.posterUrl && a.query == b.query &&
           a.generation == b.generation;
}

QVector<int> suggestionChangedRoles(const SearchSuggestionEntry& a, const SearchSuggestionEntry& b) {
    QVector<int> roles;
    if (a.mediaType != b.mediaType) {
        roles.append(SearchSuggestionModel::MediaTypeRole);
    }
    if (a.title != b.title) {
        roles.append(SearchSuggestionModel::TitleRole);
    }
    if (a.releaseInfo != b.releaseInfo) {
        roles.append(SearchSuggestionModel::ReleaseInfoRole);
    }
    if (a.posterUrl != b.posterUrl) {
        roles.append(SearchSuggestionModel::PosterSourceRole);
    }
    return roles;
}

void precomputeDerivedFields(QVector<SearchSuggestionEntry>& suggestions) {
    for (auto& suggestion : suggestions) {
        suggestion.posterSource = encodeMediaImageUrl(suggestion.posterUrl);
    }
}

} // namespace

SearchSuggestionModel::SearchSuggestionModel(QObject* parent)
    : QAbstractListModel(parent) { }

int SearchSuggestionModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_suggestions.size());
}

QVariant SearchSuggestionModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_suggestions.size()) {
        return {};
    }
    const auto& s = m_suggestions.at(index.row());
    switch (role) {
        case MediaIdRole:
            return s.mediaId;
        case MediaTypeRole:
            return s.mediaType;
        case TitleRole:
            return s.title;
        case ReleaseInfoRole:
            return s.releaseInfo;
        case PosterSourceRole:
            return s.posterSource;
        default:
            return {};
    }
}

QHash<int, QByteArray> SearchSuggestionModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {MediaIdRole, "mediaId"},         {MediaTypeRole, "mediaType"},       {TitleRole, "title"},
        {ReleaseInfoRole, "releaseInfo"}, {PosterSourceRole, "posterSource"},
    };
    return kRoleNames;
}

int SearchSuggestionModel::count() const {
    return static_cast<int>(m_suggestions.size());
}

void SearchSuggestionModel::setSuggestions(QVector<SearchSuggestionEntry> suggestions) {
    precomputeDerivedFields(suggestions);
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
        ops, m_suggestions, std::move(suggestions),
        [](const SearchSuggestionEntry& suggestion) { return suggestion.mediaId; }, suggestionFieldsEqual,
        suggestionChangedRoles);
    if (count() != previousCount) {
        emit countChanged();
    }
}

void SearchSuggestionModel::clear() {
    if (m_suggestions.isEmpty()) {
        return;
    }
    beginRemoveRows(QModelIndex(), 0, static_cast<int>(m_suggestions.size() - 1));
    m_suggestions.clear();
    endRemoveRows();
    emit countChanged();
}

} // namespace stremio::qt
