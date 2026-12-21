import { LabelTag, PriorityBadge } from "../../components/ui/Signals";
import { codeLabel, priorityLabels } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { useId, useRef, useState } from "react";
import { pickedValues, resolveCardView } from "../../api/card-views";
import { useQuery } from "@tanstack/react-query";
import { type Schema } from "../../api/session";
import {
  cardListOptions,
  labelsOptions,
  milestonesOptions,
  usePeople,
  type Column,
} from "../../api/boards";
import {
  categories,
  priorities,
  readable,
  type Scope,
} from "../../api/workspace";
import {
  Avatar,
  Button,
  Field,
  Icon,
  Input,
  MultiSelect,
  Select,
  Option,
  StatusIcon,
} from "../../components/ui";
import { FilterBar } from "../../components/ui/FilterBar";
import { cardText, PriorityIcon } from "./CardPresentation";
import { SavedViewSelect, useViews } from "./SavedViews";

const filterKeys = [
  "column",
  "category",
  "priority",
  "label",
  "milestone",
  "assignee",
];

export function useCardView(
  scope: Scope,
  boardId: string | null,
  urlSearch: string,
  columns: Column[] | null,
) {
  const labels = readable(useQuery(labelsOptions(scope))) ?? [];
  const milestones = readable(useQuery(milestonesOptions(scope))) ?? [];
  const people = usePeople(scope);
  const views = useViews(scope, boardId);
  const params = new URLSearchParams(urlSearch);
  const selected = params.get("view") ?? "default";
  const actualColumn = columns?.find(({ id }) => id === params.get("column"));
  const category = boardId
    ? actualColumn
      ? [actualColumn.category]
      : []
    : pickedValues(params.get("category"), categories);
  const priority = pickedValues(params.get("priority"), priorities);
  const label = pickedValues(
    params.get("label"),
    labels.filter((item) => !item.archived_at).map(({ id }) => id),
  );
  const milestone = pickedValues(
    params.get("milestone"),
    milestones.filter((item) => !item.archived_at).map(({ id }) => id),
  );
  const assignee = pickedValues(
    params.get("assignee"),
    people.members.map(({ principal_id }) => principal_id),
  );
  const search = params.get("q") ?? "";
  const { view, definition, requestedView } = resolveCardView(
    selected,
    boardId,
    readable(views.views) ?? [],
    readable(views.effective)?.definition,
  );
  const filters: Schema<"SavedViewFilters"> = {
    ...definition?.filters,
    ...(category.length ? { categories: category } : null),
    ...(priority.length ? { priorities: priority } : null),
    ...(label.length ? { label_ids: label } : null),
    ...(milestone.length
      ? { milestone_mode: "ids", milestone_ids: milestone }
      : null),
    ...(assignee.length
      ? { assignee_mode: "ids", assignee_ids: assignee }
      : null),
  };
  const filterCount =
    category.length +
    priority.length +
    label.length +
    milestone.length +
    assignee.length;
  const local = filterCount > 0;
  const {
    categories: status,
    completed_within_days,
    has_open_gate,
    label_ids,
    priorities: priorityList,
    ...rest
  } = filters;
  const query = local
    ? {
        ...definition?.display,
        ...rest,
        ...(status == null ? {} : { categories: status }),
        ...(completed_within_days == null ? {} : { completed_within_days }),
        ...(has_open_gate == null ? {} : { has_open_gate }),
        ...(label_ids == null ? {} : { label_ids }),
        ...(priorityList == null ? {} : { priorities: priorityList }),
      }
    : requestedView
      ? { view_id: requestedView }
      : {};
  const cardsQuery = useQuery({
    ...cardListOptions(scope, boardId, query),
    enabled:
      selected === "default"
        ? !local || views.effective.isSuccess
        : selected === "all" || views.views.isSuccess,
  });
  const cards = readable(cardsQuery)?.filter(
    (item) =>
      (!actualColumn || item.column_id === actualColumn.id) &&
      (!search.trim() ||
        `${cardText(item)} ${item.title} ${item.description ?? ""}`
          .toLowerCase()
          .includes(search.trim().toLowerCase())),
  );
  return {
    params,
    boardId,
    columns,
    actualColumn,
    category,
    priority,
    label,
    milestone,
    assignee,
    search,
    filters,
    filterCount,
    // Label, milestone and assignee options may still be loading.
    filtered:
      filterKeys.some((key) => params.get(key)) ||
      !!search.trim() ||
      !!view ||
      (selected === "default" && !!views.effective.data?.view_id),
    selected,
    views,
    labels,
    milestones,
    people,
    cardsQuery,
    cards,
  };
}

export function CardViewToolbar({
  model,
  changeParams,
  changeView,
  manage,
  secondary,
}: {
  model: ReturnType<typeof useCardView>;
  changeParams: (_params: URLSearchParams) => void;
  changeView: (_id: string) => void;
  manage: () => void;
  secondary?: React.ReactNode;
}) {
  const { t } = useLocale();
  const {
    views,
    boardId,
    selected,
    search,
    params,
    filterCount,
    columns,
    actualColumn,
    category,
    priority,
    label,
    milestone,
    assignee,
    labels,
    milestones,
    people,
  } = model;
  const [showFilters, setShowFilters] = useState(false);
  const filterId = useId();
  const filterTrigger = useRef<HTMLButtonElement>(null);
  function changeFilter(key: string, value: string) {
    const next = new URLSearchParams(params);
    if (value) next.set(key, value);
    else next.delete(key);
    changeParams(next);
  }
  function clearFilters() {
    const next = new URLSearchParams(params);
    filterKeys.forEach((key) => next.delete(key));
    filterTrigger.current?.focus();
    changeParams(next);
  }
  return (
    <div className="board-tools">
      <FilterBar
        view={
          <SavedViewSelect
            model={views}
            board={boardId}
            selected={selected}
            select={changeView}
            manage={manage}
          />
        }
        search={
          <div className="board-search">
            <Icon name="search" />
            <Input
              aria-label={t("board.searchLabel")}
              type="search"
              value={search}
              placeholder={t("board.search")}
              onChange={({ currentTarget }) =>
                changeFilter("q", currentTarget.value)
              }
            />
          </div>
        }
        filters={
          <Button
            ref={filterTrigger}
            size="sm"
            aria-expanded={showFilters}
            aria-controls={filterId}
            onClick={() => setShowFilters(!showFilters)}
            icon={<Icon name="chevron" />}
          >
            {t("common.filters")}
            {filterCount > 0 && (
              <span className="board-filter-count">{filterCount}</span>
            )}
          </Button>
        }
        secondary={secondary}
      />
      {filterCount > 0 && !showFilters && (
        <div className="board-applied">
          <div
            className="board-applied-chips"
            role="group"
            aria-label={t("common.filters")}
          >
            {actualColumn ? (
              <span className="pill">{actualColumn.name}</span>
            ) : (
              category.map((value) => (
                <span className="pill" key={value}>
                  {codeLabel(t, value)}
                </span>
              ))
            )}
            {priority.map((value) => (
              <PriorityBadge compact key={value} priority={value} />
            ))}
            {labels
              .filter((item) => label.includes(item.id))
              .map((item) => (
                <LabelTag label={item} key={item.id} />
              ))}
            {milestones
              .filter((item) => milestone.includes(item.id))
              .map((item) => (
                <span className="pill" key={item.id}>
                  {item.name}
                </span>
              ))}
            {people.members
              .filter((item) => assignee.includes(item.principal_id))
              .map((item) => (
                <span className="pill" key={item.principal_id}>
                  {item.display_name}
                </span>
              ))}
          </div>
          <Button size="sm" variant="quiet" onClick={clearFilters}>
            {t("common.clearFilters")}
          </Button>
        </div>
      )}
      <div
        className="board-filter-strip compact-controls"
        id={filterId}
        hidden={!showFilters}
      >
        {columns ? (
          <Field label={t("board.column")}>
            <Select
              value={actualColumn?.id ?? ""}
              onValueChange={(value) => changeFilter("column", value)}
            >
              <Option value="">{t("boardToolbar.anyColumn")}</Option>
              {columns.map((column) => (
                <Option
                  key={column.id}
                  value={column.id}
                  icon={<StatusIcon kind={column.category} />}
                >
                  {column.name}
                </Option>
              ))}
            </Select>
          </Field>
        ) : (
          <Field label={t("board.category")}>
            <MultiSelect
              showChips={false}
              values={category}
              placeholder={t("boardToolbar.anyCategory")}
              onValuesChange={(items) =>
                changeFilter("category", items.join(","))
              }
              options={categories.map((value) => ({
                value,
                label: codeLabel(t, value),
                icon: <StatusIcon kind={value} />,
              }))}
            />
          </Field>
        )}
        <Field label={t("board.priority")}>
          <MultiSelect
            showChips={false}
            values={priority}
            placeholder={t("board.anyPriority")}
            onValuesChange={(items) =>
              changeFilter("priority", items.join(","))
            }
            options={priorities.map((value) => ({
              value,
              label: t(priorityLabels[value]),
              presentation: <PriorityBadge priority={value} />,
              icon: <PriorityIcon value={value} />,
            }))}
          />
        </Field>
        <Field label={t("card.labels")}>
          <MultiSelect
            showChips={false}
            values={label}
            placeholder={t("boardToolbar.anyLabel")}
            onValuesChange={(items) => changeFilter("label", items.join(","))}
            options={labels
              .filter((item) => !item.archived_at)
              .map((item) => ({
                value: item.id,
                label: item.name,
                presentation: <LabelTag label={item} />,
              }))}
          />
        </Field>
        <Field label={t("boardToolbar.milestones")}>
          <MultiSelect
            showChips={false}
            values={milestone}
            placeholder={t("boardToolbar.anyMilestone")}
            onValuesChange={(items) =>
              changeFilter("milestone", items.join(","))
            }
            options={milestones
              .filter((item) => !item.archived_at)
              .map((item) => ({ value: item.id, label: item.name }))}
          />
        </Field>
        <Field label={t("card.assignees")}>
          <MultiSelect
            showChips={false}
            values={assignee}
            placeholder={t("boardToolbar.anyAssignee")}
            onValuesChange={(items) =>
              changeFilter("assignee", items.join(","))
            }
            options={people.members.map((person) => ({
              value: person.principal_id,
              label: person.display_name,
              icon: <Avatar name={person.display_name} />,
            }))}
          />
        </Field>
        {filterCount > 0 && (
          <div className="board-filter-actions">
            <Button size="sm" variant="quiet" onClick={clearFilters}>
              {t("common.clearFilters")}
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}
