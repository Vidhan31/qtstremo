#pragma once

#include <QAbstractListModel>
#include <QHash>
#include <QString>
#include <QVector>

#include <functional>
#include <utility>

namespace stremio::qt {

// Model notifications for applyKeyedDiff, supplied by the model
// itself: QAbstractListModel's begin*/end* methods are protected, so
// only a member can invoke them. Each callback wraps the matching
// protected call (and dataChanged emission) for a single row.
struct DiffOperations {
    std::function<void(int)> beginRemoveRow;
    std::function<void()> endRemoveRows;
    std::function<void(int)> beginInsertRow;
    std::function<void()> endInsertRows;
    std::function<void(int, int)> beginMoveRow;
    std::function<void()> endMoveRows;
    std::function<void(int, const QVector<int>&)> dataChanged;
};

// Multiplicity-aware keyed diff of `current` towards `desired`:
// rows whose identity left the list are removed back-to-front,
// surviving rows are moved into place, changed rows are updated in
// place, and new rows are inserted. Pagination appends therefore
// only insert at the end and keep scroll position and delegate
// state intact, unlike a full model reset.
//
// Keys are counted, not just checked for presence: snapshots may
// carry repeated IDs, and a shrinking snapshot such as [A, A, B] ->
// [A, B] must drop the surplus copy instead of stranding an extra
// row after alignment. `equal` compares the non-derived fields;
// `changedRoles` must name exactly the roles whose values differ
// between the old and new entry (including derived roles such as a
// poster source when its URL changes). When it returns no roles the
// entry is still replaced, but no dataChanged is emitted: an empty
// role list would mean "all roles" to Qt, and no visible role reads
// differently. `desired` is taken by value so setters can precompute
// derived fields on their own copy and move entries into place.
template <typename T, typename KeyFn, typename EqualFn, typename ChangedRolesFn>
void applyKeyedDiff(const DiffOperations& ops, QVector<T>& current, QVector<T>&& desired, KeyFn keyOf, EqualFn equal,
                    ChangedRolesFn changedRoles) {
    const qsizetype desiredSize = desired.size();

    QHash<QString, int> wantedCounts;
    wantedCounts.reserve(desiredSize);
    for (const auto& entry : desired) {
        wantedCounts[keyOf(entry)] += 1;
    }
    for (qsizetype i = current.size() - 1; i >= 0; --i) {
        const QString existingKey = keyOf(current.at(static_cast<int>(i)));
        auto wanted = wantedCounts.find(existingKey);
        if (wanted != wantedCounts.end() && wanted.value() > 0) {
            wanted.value() -= 1;
        } else {
            ops.beginRemoveRow(static_cast<int>(i));
            current.removeAt(static_cast<int>(i));
            ops.endRemoveRows();
        }
    }

    const auto updateInPlace = [&](int pos) {
        T& existing = current[pos];
        T& next = desired[pos];
        if (!equal(existing, next)) {
            const QVector<int> roles = changedRoles(existing, next);
            existing = std::move(next);
            if (!roles.isEmpty()) {
                ops.dataChanged(pos, roles);
            }
        }
    };

    for (qsizetype target = 0; target < desiredSize; ++target) {
        const int pos = static_cast<int>(target);
        if (pos < current.size() && keyOf(current.at(pos)) == keyOf(desired.at(pos))) {
            updateInPlace(pos);
            continue;
        }
        int existing = -1;
        for (qsizetype i = target + 1; i < current.size(); ++i) {
            if (keyOf(current.at(static_cast<int>(i))) == keyOf(desired.at(pos))) {
                existing = static_cast<int>(i);
                break;
            }
        }
        if (existing >= 0) {
            ops.beginMoveRow(existing, pos);
            T moved = current.takeAt(existing);
            current.insert(pos, std::move(moved));
            ops.endMoveRows();
            updateInPlace(pos);
        } else {
            ops.beginInsertRow(pos);
            current.insert(pos, std::move(desired[pos]));
            ops.endInsertRows();
        }
    }

    // Alignment consumes at most desiredSize rows; drop any surplus
    // leftovers from the end so the row count always matches.
    while (current.size() > desiredSize) {
        const int last = static_cast<int>(current.size() - 1);
        ops.beginRemoveRow(last);
        current.removeAt(last);
        ops.endRemoveRows();
    }
}

} // namespace stremio::qt
