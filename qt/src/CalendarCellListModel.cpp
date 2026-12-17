#include "CalendarCellListModel.h"

namespace stremio::qt {
namespace {

bool calendarItemsEqual(const QVector<CalendarMediaItemEntry>& a, const QVector<CalendarMediaItemEntry>& b) {
    if (a.size() != b.size()) {
        return false;
    }
    for (qsizetype i = 0; i < a.size(); ++i) {
        const auto& left = a.at(i);
        const auto& right = b.at(i);
        if (left.metaId != right.metaId || left.mediaType != right.mediaType || left.videoId != right.videoId ||
            left.title != right.title || left.episodeTitle != right.episodeTitle || left.season != right.season ||
            left.episode != right.episode || left.posterUrl != right.posterUrl) {
            return false;
        }
    }
    return true;
}

} // namespace

CalendarCellListModel::CalendarCellListModel(QObject* parent)
    : QAbstractListModel(parent) { }

int CalendarCellListModel::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(m_cells.size());
}

QVariant CalendarCellListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 || index.row() >= m_cells.size()) {
        return {};
    }
    const auto& row = m_cells.at(index.row());
    switch (role) {
        case BlankRole:
            return row.entry.blank;
        case DayRole:
            return row.entry.day;
        case TodayRole:
            return row.entry.today;
        case SelectedRole:
            return !row.entry.blank && m_selectedDay > 0 && row.entry.day == m_selectedDay;
        case ItemCountRole:
            return static_cast<int>(row.entry.items.size());
        case ItemsModelRole:
            return QVariant::fromValue(row.itemsModel);
        default:
            return {};
    }
}

QHash<int, QByteArray> CalendarCellListModel::roleNames() const {
    static const QHash<int, QByteArray> kRoleNames = {
        {BlankRole, "blank"},         {DayRole, "day"},
        {TodayRole, "today"},         {SelectedRole, "selected"},
        {ItemCountRole, "itemCount"}, {ItemsModelRole, "itemsModel"},
    };
    return kRoleNames;
}

int CalendarCellListModel::count() const {
    return static_cast<int>(m_cells.size());
}

void CalendarCellListModel::setCells(const QVector<CalendarCellEntry>& cells, int selectedDay) {
    const int previousCount = count();
    const int previousDay = m_selectedDay;
    m_selectedDay = selectedDay;

    // Update overlapping rows in place (positional, like
    // BoardSectionModel) so delegates and their item models survive a
    // month or selection change; only trailing rows are inserted or
    // removed when the grid height changes (35 vs 42 cells).
    const qsizetype commonCount = qMin(m_cells.size(), cells.size());
    for (qsizetype i = 0; i < commonCount; ++i) {
        const int idx = static_cast<int>(i);
        CellRow& row = m_cells[idx];
        const CalendarCellEntry& next = cells.at(idx);

        QVector<int> roles;
        if (row.entry.blank != next.blank) {
            roles.append(BlankRole);
        }
        if (row.entry.day != next.day) {
            roles.append(DayRole);
        }
        if (row.entry.today != next.today) {
            roles.append(TodayRole);
        }
        if (row.entry.items.size() != next.items.size()) {
            roles.append(ItemCountRole);
        }
        const bool wasSelected = !row.entry.blank && previousDay > 0 && row.entry.day == previousDay;
        const bool isSelected = !next.blank && selectedDay > 0 && next.day == selectedDay;
        const bool selectionChanged = wasSelected != isSelected;
        if (selectionChanged && !roles.contains(SelectedRole)) {
            roles.append(SelectedRole);
        }

        const bool itemsChanged = !calendarItemsEqual(row.entry.items, next.items);
        const bool metaChanged =
            row.entry.blank != next.blank || row.entry.day != next.day || row.entry.today != next.today;
        if (metaChanged || itemsChanged || selectionChanged) {
            row.entry = next;
            row.itemsModel->setItems(next.items);
            if (!roles.isEmpty()) {
                const QModelIndex modelIdx = index(idx);
                emit dataChanged(modelIdx, modelIdx, roles);
            }
        }
    }

    if (cells.size() > m_cells.size()) {
        beginInsertRows(QModelIndex(), static_cast<int>(m_cells.size()), static_cast<int>(cells.size() - 1));
        for (qsizetype i = m_cells.size(); i < cells.size(); ++i) {
            auto* itemsModel = new CalendarItemListModel(this);
            itemsModel->setItems(cells.at(static_cast<int>(i)).items);
            m_cells.push_back(CellRow {
                .entry = cells.at(static_cast<int>(i)),
                .itemsModel = itemsModel,
            });
        }
        endInsertRows();
    } else if (cells.size() < m_cells.size()) {
        QVector<CalendarItemListModel*> retired;
        retired.reserve(m_cells.size() - cells.size());
        beginRemoveRows(QModelIndex(), static_cast<int>(cells.size()), static_cast<int>(m_cells.size() - 1));
        while (m_cells.size() > cells.size()) {
            retired.append(m_cells.takeLast().itemsModel);
        }
        endRemoveRows();
        for (auto* model : retired) {
            if (model != nullptr) {
                model->deleteLater();
            }
        }
    }

    if (previousCount != count()) {
        emit countChanged();
    }
}

void CalendarCellListModel::setSelectedDay(int selectedDay) {
    if (m_selectedDay == selectedDay) {
        return;
    }
    const int previousDay = m_selectedDay;
    m_selectedDay = selectedDay;
    for (int i = 0; i < m_cells.size(); ++i) {
        const auto& entry = m_cells.at(i).entry;
        if (!entry.blank && (entry.day == previousDay || entry.day == selectedDay)) {
            const QModelIndex idx = index(i);
            emit dataChanged(idx, idx, {SelectedRole});
        }
    }
}

void CalendarCellListModel::clear() {
    if (m_cells.isEmpty() && m_selectedDay == 0) {
        return;
    }
    QVector<CalendarItemListModel*> retired;
    retired.reserve(m_cells.size());
    for (const auto& cell : m_cells) {
        retired.append(cell.itemsModel);
    }
    if (!m_cells.isEmpty()) {
        beginRemoveRows(QModelIndex(), 0, static_cast<int>(m_cells.size() - 1));
        m_cells.clear();
        endRemoveRows();
    }
    m_selectedDay = 0;
    for (auto* model : retired) {
        if (model != nullptr) {
            model->deleteLater();
        }
    }
    emit countChanged();
}

} // namespace stremio::qt
