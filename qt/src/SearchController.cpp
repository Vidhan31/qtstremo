#include "SearchController.h"

#include "BridgeClient.h"
#include "ControllerUtils.h"
#include "qt_bridge_cxx/lib.h"

#include <QByteArray>

namespace stremio::qt {

SearchController::SearchController(BridgeClient* bridge, QObject* parent)
    : QObject(parent)
    , m_bridge(bridge)
    , m_suggestionsModel(new SearchSuggestionModel(this))
    , m_resultsModel(new BoardSectionModel(this))
    , m_onDeviceDownloadsModel(new SearchDownloadListModel(this)) {
    if (m_bridge != nullptr) {
        connect(m_bridge, &BridgeClient::searchLocalSynced, this, &SearchController::handleLocalSynced);
        connect(m_bridge, &BridgeClient::searchSubmitted, this, &SearchController::handleSearchSubmitted);
        connect(m_bridge, &BridgeClient::searchResultsSynced, this, &SearchController::handleResultsSynced);
        connect(m_bridge, &BridgeClient::searchHistorySynced, this, &SearchController::handleHistorySynced);
        connect(m_bridge, &BridgeClient::searchDownloadsSynced, this, &SearchController::handleDownloadsSynced);
        connect(m_bridge, &BridgeClient::profileSwitchedCleanup, this, &SearchController::handleProfileSwitchedCleanup);
        m_bridge->replaySearchState();
    }
}

SearchController* SearchController::create(QQmlEngine* qmlEngine, QJSEngine* jsEngine) {
    return createBridgeController<SearchController>(qmlEngine, jsEngine);
}

QString SearchController::query() const {
    return m_query;
}

QString SearchController::submittedQuery() const {
    return m_submittedQuery;
}

int SearchController::catalogCount() const {
    return m_catalogCount;
}

int SearchController::catalogsWithResults() const {
    return m_catalogsWithResults;
}

int SearchController::failedCatalogCount() const {
    return m_failedCatalogCount;
}

bool SearchController::loading() const {
    return m_loading;
}

bool SearchController::hasSuggestions() const {
    return m_suggestionsModel->count() > 0;
}

QStringList SearchController::recentSearches() const {
    return m_recentSearches;
}

bool SearchController::hasRecentSearches() const {
    return !m_recentSearches.isEmpty();
}

SearchSuggestionModel* SearchController::suggestionsModel() const {
    return m_suggestionsModel;
}

BoardSectionModel* SearchController::resultsModel() const {
    return m_resultsModel;
}

SearchDownloadListModel* SearchController::onDeviceDownloadsModel() const {
    return m_onDeviceDownloadsModel;
}

void SearchController::editQuery(const QString& query) {
    ++m_queryGeneration;
    if (m_query != query) {
        m_query = query;
        emit queryChanged();
    }
    m_suggestionsModel->clear();
    emit suggestionsChanged();
    if (m_bridge.isNull()) {
        return;
    }
    const QByteArray utf8 = query.toUtf8();
    const auto generation = m_queryGeneration;
    m_bridge->withActiveSession(
        [&utf8, generation](const auto& session) { session.search_query_edited(toRustStr(utf8), generation); });
}

void SearchController::submitSearch(const QString& query) {
    ++m_queryGeneration;
    if (m_query != query) {
        m_query = query;
        emit queryChanged();
    }
    m_suggestionsModel->clear();
    emit suggestionsChanged();
    if (m_bridge.isNull()) {
        return;
    }
    const QByteArray utf8 = query.toUtf8();
    const auto generation = m_queryGeneration;
    m_bridge->withActiveSession(
        [&utf8, generation](const auto& session) { session.search_submit(toRustStr(utf8), generation); });
}

void SearchController::openItem(const QString& mediaId, const QString& mediaType, const QString& videoId) {
    ++m_queryGeneration;
    m_suggestionsModel->clear();
    emit suggestionsChanged();
    if (m_bridge.isNull()) {
        return;
    }
    const QByteArray idUtf8 = mediaId.toUtf8();
    const QByteArray typeUtf8 = mediaType.toUtf8();
    const QByteArray vidUtf8 = videoId.toUtf8();
    const auto generation = m_queryGeneration;
    m_bridge->withActiveSession([&idUtf8, &typeUtf8, &vidUtf8, generation](const auto& session) {
        session.search_open_item(toRustStr(idUtf8), toRustStr(typeUtf8), toRustStr(vidUtf8), generation);
    });
}

void SearchController::catalogVisible(int index) {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([index](const auto& session) { session.search_catalog_visible(index); });
}

void SearchController::catalogRetry(int index) {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([index](const auto& session) { session.search_catalog_retry(index); });
}

void SearchController::loadNextPage(int index) {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([index](const auto& session) { session.search_catalog_load_next_page(index); });
}

void SearchController::clearSuggestions() {
    if (m_suggestionsModel->count() > 0) {
        m_suggestionsModel->clear();
        emit suggestionsChanged();
    }
}

void SearchController::playDownload(const QString& downloadId) {
    if (m_bridge.isNull() || downloadId.isEmpty()) {
        return;
    }
    const QByteArray utf8 = downloadId.toUtf8();
    m_bridge->withActiveSession([&utf8](const auto& session) { session.downloads_play(toRustStr(utf8)); });
}

void SearchController::handleLocalSynced(const QVector<SearchSuggestionEntry>& suggestions) {
    if (suggestions.isEmpty()) {
        return;
    }
    const auto& query = suggestions.constFirst().query;
    const auto generation = suggestions.constFirst().generation;
    if (query != m_query || generation != m_queryGeneration) {
        return;
    }
    for (const auto& suggestion : suggestions) {
        if (suggestion.query != query || suggestion.generation != generation) {
            return;
        }
    }
    m_suggestionsModel->setSuggestions(suggestions);
    emit suggestionsChanged();
}

void SearchController::handleSearchSubmitted(const QString& query) {
    if (m_submittedQuery != query) {
        m_submittedQuery = query;
        emit submittedQueryChanged();
    }
    m_suggestionsModel->clear();
    emit suggestionsChanged();
}

void SearchController::handleResultsSynced(const SearchResultsSyncState& state) {
    m_catalogCount = state.catalogCount;
    m_catalogsWithResults = 0;
    m_failedCatalogCount = 0;
    for (const auto& section : state.sections) {
        if (!section.items.isEmpty()) {
            ++m_catalogsWithResults;
        } else if (!section.errorMessage.isEmpty()) {
            ++m_failedCatalogCount;
        }
    }
    m_loading = state.loading;
    m_resultsModel->setSections(state.sections);
    emit resultsChanged();
}

void SearchController::handleHistorySynced(const QStringList& queries) {
    if (m_recentSearches != queries) {
        m_recentSearches = queries;
        emit recentSearchesChanged();
    }
}

void SearchController::handleDownloadsSynced(const QVector<SearchDownloadEntry>& items) {
    m_onDeviceDownloadsModel->setItems(items);
}

void SearchController::handleProfileSwitchedCleanup() {
    ++m_queryGeneration;
    m_query.clear();
    m_submittedQuery.clear();
    m_catalogCount = 0;
    m_catalogsWithResults = 0;
    m_failedCatalogCount = 0;
    m_loading = false;
    m_recentSearches.clear();
    m_suggestionsModel->clear();
    m_resultsModel->clear();
    m_onDeviceDownloadsModel->clear();
    emit queryChanged();
    emit submittedQueryChanged();
    emit suggestionsChanged();
    emit resultsChanged();
    emit recentSearchesChanged();
}

} // namespace stremio::qt
