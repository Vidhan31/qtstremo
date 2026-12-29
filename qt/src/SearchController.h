#pragma once

#include "BoardSectionModel.h"
#include "BridgeTypes.h"
#include "SearchDownloadListModel.h"
#include "SearchSuggestionModel.h"

#include <QObject>
#include <QPointer>
#include <QString>
#include <QStringList>
#include <QtQml/qqmlregistration.h>

#include <cstdint>

class QJSEngine;
class QQmlEngine;

namespace stremio::qt {

class BridgeClient;

class SearchController : public QObject {
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

    Q_PROPERTY(QString query READ query NOTIFY queryChanged FINAL)
    Q_PROPERTY(QString submittedQuery READ submittedQuery NOTIFY submittedQueryChanged FINAL)
    Q_PROPERTY(int catalogCount READ catalogCount NOTIFY resultsChanged FINAL)
    Q_PROPERTY(int catalogsWithResults READ catalogsWithResults NOTIFY resultsChanged FINAL)
    Q_PROPERTY(int failedCatalogCount READ failedCatalogCount NOTIFY resultsChanged FINAL)
    Q_PROPERTY(bool loading READ loading NOTIFY resultsChanged FINAL)
    Q_PROPERTY(bool hasSuggestions READ hasSuggestions NOTIFY suggestionsChanged FINAL)
    Q_PROPERTY(QStringList recentSearches READ recentSearches NOTIFY recentSearchesChanged FINAL)
    Q_PROPERTY(bool hasRecentSearches READ hasRecentSearches NOTIFY recentSearchesChanged FINAL)
    Q_PROPERTY(stremio::qt::SearchSuggestionModel* suggestionsModel READ suggestionsModel CONSTANT FINAL)
    Q_PROPERTY(stremio::qt::BoardSectionModel* resultsModel READ resultsModel CONSTANT FINAL)
    Q_PROPERTY(stremio::qt::SearchDownloadListModel* onDeviceDownloadsModel READ onDeviceDownloadsModel CONSTANT FINAL)

public:
    explicit SearchController(BridgeClient* bridge, QObject* parent = nullptr);
    static SearchController* create(QQmlEngine* qmlEngine, QJSEngine* jsEngine);

    QString query() const;
    QString submittedQuery() const;
    int catalogCount() const;
    int catalogsWithResults() const;
    int failedCatalogCount() const;
    bool loading() const;
    bool hasSuggestions() const;
    QStringList recentSearches() const;
    bool hasRecentSearches() const;
    SearchSuggestionModel* suggestionsModel() const;
    BoardSectionModel* resultsModel() const;
    SearchDownloadListModel* onDeviceDownloadsModel() const;

    Q_INVOKABLE void editQuery(const QString& query);
    Q_INVOKABLE void submitSearch(const QString& query);
    Q_INVOKABLE void openItem(const QString& mediaId, const QString& mediaType, const QString& videoId);
    Q_INVOKABLE void catalogVisible(int index);
    Q_INVOKABLE void loadNextPage(int index);
    Q_INVOKABLE void catalogRetry(int index);
    Q_INVOKABLE void clearSuggestions();
    Q_INVOKABLE void playDownload(const QString& downloadId);

signals:
    void queryChanged();
    void submittedQueryChanged();
    void suggestionsChanged();
    void resultsChanged();
    void recentSearchesChanged();

private:
    void handleLocalSynced(const QVector<SearchSuggestionEntry>& suggestions);
    void handleSearchSubmitted(const QString& query);
    void handleResultsSynced(const SearchResultsSyncState& state);
    void handleHistorySynced(const QStringList& queries);
    void handleDownloadsSynced(const QVector<SearchDownloadEntry>& items);
    void handleProfileSwitchedCleanup();

    QPointer<BridgeClient> m_bridge;
    SearchSuggestionModel* m_suggestionsModel = nullptr;
    BoardSectionModel* m_resultsModel = nullptr;
    SearchDownloadListModel* m_onDeviceDownloadsModel = nullptr;
    QString m_query;
    QString m_submittedQuery;
    int m_catalogCount = 0;
    int m_catalogsWithResults = 0;
    int m_failedCatalogCount = 0;
    bool m_loading = false;
    QStringList m_recentSearches;
    std::uint64_t m_queryGeneration = 0;
};

} // namespace stremio::qt
