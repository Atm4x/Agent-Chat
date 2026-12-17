//! Separate stack frames for the validated visual tree. Do not merge unrelated
//! builder temporaries into one large frame on every recursive descent.
use super::*;

impl Render<'_, '_> {
    // Keep this frame thin: it stays on the native UI stack for every nested node.
    // Unrelated branch-specific Rune builders belong in out-of-line handlers.
    #[inline(never)]
    pub(super) fn try_node(
        &self,
        n: &Node,
        path: &str,
        resolved: Option<&crate::layout_model::ResolvedBox<'_>>,
    ) -> Result<El, String> {
        use Node::*;
        let key = format!("v-{}-{}-{path}", self.scope.message, self.scope.block);
        match n {
            Document { .. } => self.render_document(n, path),
            Box { .. } => self.render_box(n, path, key, resolved),
            Typography { .. } => self.render_typography(n),
            SegmentBar { .. } => self.render_segment_bar(n),
            FileTree { .. } => self.render_file_tree(n, key),
            Diff { .. } => self.render_diff(n, key),
            DiffRef { .. } => Err("Diff snapshot requires a stored agent message".into()),
            ImageComparison { .. } => self.render_image_comparison(n),
            Icon { .. } => self.render_icon(n),
            Benchmark { .. } => self.render_benchmark(n),
            Column { .. } => self.render_column(n, path),
            Row { .. } => self.render_row(n, path),
            Grid { .. } => self.render_grid(n, path),
            Card { .. } => self.render_card(n, path),
            Text { .. } => self.render_text(n),
            ComputedText { .. } => self.render_computed_text(n),
            RichText { .. } => self.render_rich_text(n),
            Markdown { .. } => self.render_markdown(n),
            Math { .. } => self.render_math(n),
            Divider => self.render_divider(),
            Badge { .. } => self.render_badge(n),
            Callout { .. } => self.render_callout(n, path),
            LocalScope { .. } => self.render_local_scope(n, path),
            Repeat { .. } => self.render_repeat(n, path, key, resolved),
            DataTable { .. } => self.render_data_table(n, key),
            Waterfall { .. } => self.render_waterfall(n),
            Section { .. } => self.render_section(n, path),
            Tabs { .. } => self.render_tabs(n, path, key),
            Carousel { .. } => self.render_carousel(n, path, key),
            Tooltip { .. } => self.render_tooltip(n, path),
            Popover { .. } => self.render_popover(n, path, key),
            Disclosure { .. } => self.render_disclosure(n, path),
            Flowchart { .. } => self.render_flowchart(n, key),
            Surface3d { .. } => self.render_surface3d(n),
            ChoiceCards { .. } => self.render_choice_cards(n, key),
            Quiz { .. } => self.render_quiz(n, path, key),
            Radio { .. } => self.render_radio(n, key),
            Switch { .. } => self.render_switch(n),
            FieldFeedback { .. } => self.render_field_feedback(n, path),
            Form { .. } => self.render_form(n, path, key),
            Donut { .. } => self.render_donut(n),
            Parametric { .. } => self.render_parametric(n),
            Value { .. } => self.render_value(n),
            Metrics { .. } => self.render_metrics(n),
            Bars { .. } => self.render_bars(n, path, key),
            LineChart { .. } => self.render_line_chart(n, path, key),
            Table { .. } => self.render_table(n),
            Progress { .. } => self.render_progress(n),
            Slider { .. } => self.render_slider(n, key),
            Checkbox { .. } => self.render_checkbox(n),
            Select { .. } => self.render_select(n, key),
            Input { .. } => self.render_input(n, key),
            Button { .. } => self.render_button(n),
            If { .. } => self.render_if(n, path),
            Plot { .. } => self.render_plot(n, path),
            Heatmap { .. } => self.render_heatmap(n),
            Image { .. } => self.render_image(n),
            Graphics { .. } => self.render_graphics(n, path),
            Scene { .. } => self.render_scene(n),
        }
    }

    #[inline(never)]
    fn render_document(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::Document { children, .. } = n else {
            unreachable!("node dispatch")
        };
        Ok(col()
            .w_full()
            .gap(12.)
            .children(self.children(children, path)))
    }

    #[inline(never)]
    fn render_box(
        &self,
        n: &Node,
        path: &str,
        key: String,
        resolved: Option<&crate::layout_model::ResolvedBox<'_>>,
    ) -> Result<El, String> {
        let Node::Box { style, children } = n else {
            unreachable!("node dispatch")
        };
        let out = {
            let mut elements = Vec::new();
            for (i, n) in children.iter().enumerate() {
                elements.push(self.node_in(
                    n,
                    &format!("{path}-{i}"),
                    matches!(style.direction, crate::layout_model::Axis::Row),
                ));
            }
            crate::layout_ui::container(resolved.ok_or("Missing resolved layout")?, elements)
                .key(format!("{key}-box"))
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_column(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::Column { gap, children } = n else {
            unreachable!("node dispatch")
        };
        Ok(col()
            .w_full()
            .gap(crate::numeric_prop::Rule::Inclusive(0., 24.).resolve(
                gap,
                self.vars,
                "Layout gap",
            )? as f32)
            .children(self.children(children, path)))
    }

    #[inline(never)]
    fn render_row(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::Row { gap, children } = n else {
            unreachable!("node dispatch")
        };
        let out = {
            let root = row().w_full().items_center().gap(
                crate::numeric_prop::Rule::Inclusive(0., 24.).resolve(
                    gap,
                    self.vars,
                    "Layout gap",
                )? as f32,
            );
            let elements = self.children(children, path);
            if children.iter().all(|n| matches!(n, Node::Button { .. })) {
                root.justify_start().flex_wrap().children(elements)
            } else {
                root.children(children.iter().zip(elements).map(|(n, e)| {
                    if matches!(
                        n,
                        Node::Button { .. } | Node::Badge { .. } | Node::Icon { .. }
                    ) {
                        e.w_fit().shrink()
                    } else {
                        e.w(0.).grow(1.).min_w(0.)
                    }
                }))
            }
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_grid(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::Grid { columns, children } = n else {
            unreachable!("node dispatch")
        };
        Ok(col()
            .w_full()
            .equal_columns(crate::numeric_prop::Rule::Integer(1, 4).resolve(
                columns,
                self.vars,
                "Grid columns",
            )? as usize)
            .gap(12.)
            .children(self.children(children, path)))
    }

    #[inline(never)]
    fn render_card(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::Card { title, children } = n else {
            unreachable!("node dispatch")
        };
        let out = {
            let title = self.prop(title)?;
            crate::visual_style::card()
                .children((!title.is_empty()).then(|| label(title, 17., 650., INK)))
                .children(self.children(children, path))
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_rich_text(&self, n: &Node) -> Result<El, String> {
        let Node::RichText { runs } = n else {
            unreachable!("node dispatch")
        };
        let out = {
            let mut value = String::new();
            let mut spans = Vec::new();
            for run in runs {
                let start = value.len();
                let part = self.string(&run.text);
                value.push_str(&part);
                if value.len() > 16384 {
                    return Err("Rich text expanded size limit".into());
                }
                let mut span =
                    rune::Span::new(start, value.len()).color(c(tone_color(run.tone, &part)));
                if run.bold {
                    span = span.bold();
                }
                if run.mono {
                    span = span.mono();
                }
                spans.push(span);
            }
            label(value, 14., 400., INK).spans(spans).selectable(true)
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_markdown(&self, n: &Node) -> Result<El, String> {
        let Node::Markdown { text } = n else {
            unreachable!("node dispatch")
        };
        Ok(self.markdown(&self.string(text)))
    }

    #[inline(never)]
    fn render_math(&self, n: &Node) -> Result<El, String> {
        let Node::Math { tex } = n else {
            unreachable!("node dispatch")
        };
        Ok(self.markdown(&format!("$$\n{tex}\n$$")))
    }

    #[inline(never)]
    fn render_callout(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::Callout {
            title,
            tone,
            children,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let (ink, bg) = status_colors(*tone);
            col()
                .w_full()
                .gap(6.)
                .padding(12.)
                .radius(10.)
                .fill(c(bg))
                .border_sides([0., 0., 0., 3.], c(ink))
                .child(label(self.prop(title)?, 13., 600., ink))
                .children(self.children(children, path))
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_local_scope(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::LocalScope {
            state: locals,
            derived,
            children,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let (local_values, local_bindings) = if locals.is_empty() {
                (Vars::new(), BTreeMap::new())
            } else {
                let prefix = self
                    .instance_row
                    .ok_or("Local mutable scope requires a repeated row")?;
                self.state
                    .visual
                    .instance_values(self.scope, prefix, path, locals)
            };
            let local_env = Overlay {
                parent: self.vars,
                local: &local_values,
            };
            let mut defaults = self.defaults.clone();
            if !locals.is_empty() {
                Rc::make_mut(&mut defaults).extend(locals.clone());
            }
            let mut bindings = self.bindings.clone();
            if !local_bindings.is_empty() {
                Rc::make_mut(&mut bindings).extend(local_bindings);
            }
            let mut lexical = self.lexical.clone();
            let output = if !derived.is_empty() {
                let plan = self
                    .plan
                    .lexical_plan(n)
                    .ok_or("Missing compiled local dependency plan")?
                    .clone();
                let result = self.lexical_cache.borrow_mut().evaluate_layer(
                    n as *const Node as usize,
                    path,
                    &local_env,
                    &plan,
                );
                lexical.push(LexicalFrame::Derived { plan });
                Some(result)
            } else {
                None
            };
            let empty_values = Vars::new();
            let env = crate::data_ui::DerivedEnvironment {
                parent: &local_env,
                values: output.as_ref().map(|o| &o.values).unwrap_or(&empty_values),
                definitions: derived,
            };
            let vars = if derived.is_empty() {
                &local_env as &dyn VarRead
            } else {
                &env as &dyn VarRead
            };
            let ctx = Render {
                preview_budget: self.preview_budget,
                markdown_style: self.markdown_style,
                lexical_cache: self.lexical_cache,
                form_report: self.form_report,
                feedback: None,
                scope: self.scope,
                bindings: &bindings,
                instance_row: self.instance_row,
                lexical: &lexical,
                vars,
                defaults: &defaults,
                datasets: self.datasets,
                plan: self.plan,
                derived_plan: self.derived_plan,
                state: self.state,
                k: self.k,
                agent: self.agent,
            };
            col()
                .w_full()
                .gap(10.)
                .children(ctx.children(children, path))
                .children(
                    output
                        .iter()
                        .flat_map(|o| o.errors.iter().cloned())
                        .map(|e| ctx.error(e)),
                )
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_repeat(
        &self,
        n: &Node,
        path: &str,
        key: String,
        resolved: Option<&crate::layout_model::ResolvedBox<'_>>,
    ) -> Result<El, String> {
        let Node::Repeat {
            source,
            alias,
            filter,
            style,
            children,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let rows =
                self.state
                    .visual
                    .resolve_rows(self.scope, source, self.datasets, self.vars)?;
            let namespace = match source {
                crate::collection::RowSource::Dataset(name) => name.clone(),
                crate::collection::RowSource::Expression(_) => {
                    let digest = ring::digest::digest(&ring::digest::SHA256, path.as_bytes());
                    let mut namespace = String::with_capacity(33);
                    namespace.push('!');
                    crate::collection::push_hex(&mut namespace, &digest.as_ref()[..16]);
                    namespace
                }
            };
            let field_prefix = crate::data_ui::row_prefix(alias.as_deref())?;
            let mut items = Vec::new();
            let epoch = if item_memo_enabled() {
                self.plan.begin_items(n)
            } else {
                None
            };
            for item in rows.iter() {
                let row_bindings = crate::data_ui::RowBindings::new(item, &field_prefix);
                let vars = Overlay {
                    parent: self.vars,
                    local: &row_bindings,
                };
                if let Some(f) = filter {
                    if !f
                        .eval(&vars)?
                        .boolean()
                        .ok_or("Repeat filter requires boolean")?
                    {
                        continue;
                    }
                }
                let id = crate::collection::row_key(&item.id);
                let item_key = format!("{key}-item-{id}");
                let build = || {
                    #[cfg(test)]
                    record_item_build(&item_key);
                    let prefix = nested_row_prefix(self.instance_row, &namespace, &item.id);
                    let mut lexical = self.lexical.clone();
                    lexical.push(LexicalFrame::Row {
                        source: source.clone(),
                        id: item.id.clone(),
                        prefix: field_prefix.clone(),
                        filter: filter.clone(),
                    });
                    let ctx = Render {
                        preview_budget: self.preview_budget,
                        markdown_style: self.markdown_style,
                        lexical_cache: self.lexical_cache,
                        form_report: self.form_report,
                        feedback: None,
                        scope: self.scope,
                        bindings: self.bindings,
                        instance_row: Some(&prefix),
                        lexical: &lexical,
                        vars: &vars,
                        defaults: self.defaults,
                        datasets: self.datasets,
                        plan: self.plan,
                        derived_plan: self.derived_plan,
                        state: self.state,
                        k: self.k,
                        agent: self.agent,
                    };
                    let mut element = col()
                        .key(item_key.clone())
                        .w_full()
                        .gap(6.)
                        .children(ctx.children(children, &format!("{path}-item-{id}")));
                    if let Some(style) = style
                        .as_ref()
                        .filter(|style| matches!(style.direction, crate::layout_model::Axis::Row))
                    {
                        element = if style.wrap {
                            element.w_fit().shrink()
                        } else {
                            element.w(0.).grow(1.).min_w(0.)
                        };
                    }
                    element
                };
                let version = if item_memo_enabled() {
                    self.plan.repeat_item_version(n, &item_key, &vars, |name| {
                        self.datasets.get(name).map(|dataset| {
                            self.state
                                .visual
                                .dataset_snapshot(self.scope, name, dataset)
                                .identity()
                        })
                    })
                } else {
                    None
                };
                let element = if let Some(version) = version {
                    rune::memo(item_key.clone(), version, build)
                } else {
                    build()
                };
                items.push(element);
            }
            if let Some(epoch) = epoch {
                self.plan.finish_items(n, &key, epoch);
            }
            if items.is_empty() {
                items.push(label("No matching items", 12., 400., MUTED));
            }
            if let Some(style) = resolved {
                crate::layout_ui::container(style, items)
            } else {
                col().w_full().gap(8.).children(items)
            }
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_data_table(&self, n: &Node, key: String) -> Result<El, String> {
        let Node::DataTable {
            source,
            columns,
            query,
            sort,
            selection,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            use crate::collection::{RowSource, ValueType};
            use crate::layout_ui::{TableTrack, table_frame, table_line};
            let tracks_for = |schema: &crate::collection::Schema| {
                columns
                    .iter()
                    .map(|column| {
                        TableTrack::new(schema.get(&column.field) == Some(&ValueType::Number), None)
                    })
                    .collect::<Vec<_>>()
            };
            let (tracks, rows) = match source {
                RowSource::Dataset(name) => {
                    let dataset = self.datasets.get(name).ok_or("Unknown dataset")?;
                    (
                        tracks_for(dataset.schema_ref()),
                        self.state
                            .visual
                            .dataset_snapshot(self.scope, name, dataset)
                            .clone(),
                    )
                }
                RowSource::Expression(source) => {
                    let (schema, rows) = source.project(self.vars)?;
                    (tracks_for(&schema), rows)
                }
            };
            let headers = columns
                .iter()
                .map(|c| self.prop(&c.label))
                .collect::<Result<Vec<_>, _>>()?;
            let units = columns
                .iter()
                .map(|c| self.prop(&c.unit).map(RuntimeValue::Text))
                .collect::<Result<Vec<_>, _>>()?;
            let alignments = tracks
                .iter()
                .map(|track| RuntimeValue::Bool(track.numeric()))
                .collect::<Vec<_>>();
            let get = |v: &Option<String>| {
                v.as_ref()
                    .and_then(|v| self.vars.get(v))
                    .map(RuntimeValue::display)
                    .unwrap_or_default()
            };
            let (query_value, sort_value, selected) = (get(query), get(sort), get(selection));
            let visible = crate::data_ui::table_rows(&rows, columns, &query_value, &sort_value);
            let event = (sort.is_some() || selection.is_some()).then(|| {
                std::rc::Rc::new(TableEvent {
                    scope: self.scope,
                    context: self.event_context(&dsl::ChangeHandler::default()),
                    source: source.clone(),
                    columns: columns.clone(),
                    query: query.clone(),
                    sort: sort.clone(),
                    selection: selection.clone(),
                })
            });
            let mut header = table_line(true, false, false);
            for (i, column) in columns.iter().enumerate() {
                let active_sort = sort_value == format!("{}:asc", column.field)
                    || sort_value == format!("{}:desc", column.field);
                let arrow = if sort_value == format!("{}:asc", column.field) {
                    " ↑"
                } else if sort_value == format!("{}:desc", column.field) {
                    " ↓"
                } else if sort.is_some() {
                    " ↕"
                } else {
                    ""
                };
                let caption = format!("{}{arrow}", headers[i]);
                let mut cell = tracks[i]
                    .cell(
                        caption.clone(),
                        true,
                        if active_sort { ACCENT } else { MUTED },
                        sort.is_none(),
                    )
                    .key(format!("{key}-header-{i}"));
                if let Some(event) = event.as_ref().filter(|_| sort.is_some()) {
                    let event = event.clone();
                    let field = column.field.clone();
                    cell = cell.label(caption).focusable(true).role("button").on_press(
                        move |s: &mut State| {
                            if let Err(error) = event.sort(s, &field) {
                                s.visual_error(error);
                            }
                        },
                    );
                }
                header = header.child(cell);
            }
            let mut root = table_frame(false).child(header);
            let epoch = if item_memo_enabled() {
                self.plan.begin_items(n)
            } else {
                None
            };
            for item in &visible {
                let active = selected == item.id;
                let row_key = format!("{key}-row-{}", crate::collection::row_key(&item.id));
                // Validate before entering the memo closure, retaining the
                // existing missing-field diagnostic even on a reused row.
                if columns
                    .iter()
                    .any(|column| column.field != "id" && !item.values.contains_key(&column.field))
                {
                    return Err("Missing table field".into());
                }
                let active_value = RuntimeValue::Bool(active);
                let inputs = columns
                    .iter()
                    .map(|column| item.values.get(&column.field))
                    .chain(units.iter().map(Some))
                    .chain(alignments.iter().map(Some))
                    .chain(std::iter::once(Some(&active_value)));
                let version =
                    item_memo_enabled().then(|| self.plan.table_row_version(n, &row_key, inputs));
                let build = || {
                    #[cfg(test)]
                    record_item_build(&row_key);
                    let mut line = table_line(false, false, active).key(row_key.clone());
                    for (i, column) in columns.iter().enumerate() {
                        let value = crate::data_ui::table_cell(item, &column.field)
                            .expect("validated table field")
                            .display();
                        let ink = if column.tone.is_some() {
                            tone_color(column.tone, &value)
                        } else {
                            INK
                        };
                        let RuntimeValue::Text(unit) = &units[i] else {
                            unreachable!("resolved unit is text")
                        };
                        line = line.child(
                            tracks[i]
                                .cell(format!("{value}{unit}"), false, ink, selection.is_none())
                                .key(format!("{row_key}-cell-{i}")),
                        );
                    }
                    if let Some(event) = event.as_ref().filter(|_| selection.is_some()) {
                        let event = event.clone();
                        let id = item.id.clone();
                        line = line
                            .role("button")
                            .focusable(true)
                            .focus_selected(active)
                            .hover(c(if active {
                                crate::visual_style::SELECTED
                            } else {
                                crate::visual_style::PANEL
                            }))
                            .on_press(move |s: &mut State| {
                                if let Err(error) = event.select(s, &id) {
                                    s.visual_error(error);
                                }
                            });
                    }
                    line
                };
                let line = if let Some(version) = version {
                    rune::memo(row_key.clone(), version, build)
                } else {
                    build()
                };
                root = root.child(line);
            }
            if let Some(epoch) = epoch {
                self.plan.finish_items(n, &key, epoch);
            }
            if visible.is_empty() {
                root = root.child(
                    col()
                        .w_full()
                        .padding(16.)
                        .border_sides([1., 0., 0., 0.], c(EDGE))
                        .items_center()
                        .child(label(
                            if rows.is_empty() {
                                "No rows"
                            } else {
                                "No matching rows"
                            },
                            13.,
                            400.,
                            MUTED,
                        )),
                );
            }
            root.child(
                col()
                    .w_full()
                    .px(12.)
                    .py(8.)
                    .border_sides([1., 0., 0., 0.], c(EDGE))
                    .child(label(
                        format!("{} of {} rows", visible.len(), rows.len()),
                        11.,
                        400.,
                        MUTED,
                    )),
            )
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_section(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::Section {
            title,
            description,
            children,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let description = self.prop(description)?;
            col()
                .w_full()
                .gap(9.)
                .child(label(self.prop(title)?, 16., 650., INK))
                .children((!description.is_empty()).then(|| label(description, 13., 400., MUTED)))
                .children(self.children(children, path))
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_tabs(&self, n: &Node, path: &str, key: String) -> Result<El, String> {
        let Node::Tabs {
            var,
            tabs,
            on_change,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let Some(RuntimeValue::Text(value)) = self.vars.get(var) else {
                return Err("Tabs require a text variable".into());
            };
            let selected = tabs
                .iter()
                .position(|t| &t.value == value)
                .ok_or("Unknown selected tab")?;
            let event = self.control_event(var, on_change);
            let mut header = row()
                .w_full()
                .gap(12.)
                .flex_wrap()
                .border_sides([0., 0., 1., 0.], c(EDGE));
            for (i, t) in tabs.iter().enumerate() {
                let val = t.value.clone();
                let event = event.clone();
                let active = i == selected;
                header = header.child(
                    col()
                        .key(format!("{key}-tab-{i}"))
                        .w_fit()
                        .gap(6.)
                        .items_center()
                        .child(label(
                            self.prop(&t.label)?,
                            13.,
                            600.,
                            if active { ACCENT } else { MUTED },
                        ))
                        .child(col().w_full().h(2.).fill(if active {
                            c(ACCENT)
                        } else {
                            rune::Color::TRANSPARENT
                        }))
                        .role("tab")
                        .focusable(true)
                        .focus_selected(active)
                        .on_press(move |s: &mut State| {
                            event.fire(s, RuntimeValue::Text(val.clone()))
                        }),
                );
            }
            col()
                .w_full()
                .gap(12.)
                .child(header)
                .children(self.guarded_children(
                    &tabs[selected].children,
                    &format!("{path}-tab-{selected}"),
                    LexicalFrame::ValueGuard {
                        var: var.clone(),
                        expected: RuntimeValue::Text(value.clone()),
                    },
                ))
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_carousel(&self, n: &Node, path: &str, key: String) -> Result<El, String> {
        let Node::Carousel {
            var,
            slides,
            on_change,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let Some(RuntimeValue::Text(value)) = self.vars.get(var) else {
                return Err("Carousel requires text state".into());
            };
            let selected = slides
                .iter()
                .position(|slide| &slide.value == value)
                .ok_or("Unknown selected slide")?;
            let event = self.control_event(var, on_change);
            let navigate = |caption: &str, target: Option<usize>| {
                let event = event.clone();
                let value = target.map(|i| slides[i].value.clone());
                rune_kit::Button::new(caption)
                    .variant(rune_kit::ButtonVariant::Outline)
                    .disabled(value.is_none())
                    .on_press(move |s: &mut State| {
                        if let Some(value) = &value {
                            match event.commit(s, RuntimeValue::Text(value.clone())) {
                                Ok(()) => s.visual.active_popup = None,
                                Err(error) => s.visual_error(error),
                            }
                        }
                    })
                    .build(self.k)
                    .w_fit()
            };
            let page = &slides[selected];
            let header = row()
                .w_full()
                .items_center()
                .gap(8.)
                .child(
                    navigate("‹", selected.checked_sub(1))
                        .key(format!("{key}-prev"))
                        .help("Previous slide"),
                )
                .child(col().grow(1.).min_w(0.).items_center().child(label(
                    self.prop(&page.label)?,
                    13.,
                    600.,
                    INK,
                )))
                .child(label(
                    format!("{} / {}", selected + 1, slides.len()),
                    11.,
                    450.,
                    MUTED,
                ))
                .child(
                    navigate("›", (selected + 1 < slides.len()).then_some(selected + 1))
                        .key(format!("{key}-next"))
                        .help("Next slide"),
                );
            let page_path = format!("{path}-slide-{}", crate::collection::row_key(&page.value));
            col()
                .w_full()
                .gap(10.)
                .child(header)
                .children(self.guarded_children(
                    &page.children,
                    &page_path,
                    LexicalFrame::ValueGuard {
                        var: var.clone(),
                        expected: RuntimeValue::Text(value.clone()),
                    },
                ))
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_tooltip(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::Tooltip { text, children } = n else {
            unreachable!("node dispatch")
        };
        Ok(col()
            .w_full()
            .gap(6.)
            .children(self.children(children, path))
            .help(self.string(text)))
    }

    #[inline(never)]
    fn render_popover(&self, n: &Node, path: &str, key: String) -> Result<El, String> {
        let Node::Popover {
            label: caption,
            placement,
            children,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            use crate::dsl::PopupPlacement::*;
            use rune_kit::{Placement, headless::Popover, popover};
            let position = match placement {
                BottomStart => Placement::BottomStart,
                BottomEnd => Placement::BottomEnd,
                TopStart => Placement::TopStart,
                TopEnd => Placement::TopEnd,
                Left => Placement::Left,
                Right => Placement::Right,
            };
            let identity = (self.scope, path.to_owned());
            let open = self.state.visual.active_popup.as_ref() == Some(&identity);
            let name = self.prop(caption)?;
            if name.trim().is_empty() || name.len() > 256 {
                return Err("Invalid popover label".into());
            }
            let visibility_identity = identity.clone();
            let close_identity = identity.clone();
            let trigger = rune_kit::Button::new(&name)
                .variant(rune_kit::ButtonVariant::Outline)
                .on_press(move |s: &mut State| {
                    s.visual.active_popup = if s.visual.active_popup.as_ref() == Some(&identity) {
                        None
                    } else {
                        Some(identity.clone())
                    };
                })
                .build(self.k)
                .w_fit();
            let popup = Popover::new(&key)
                .trigger(trigger)
                .open(open)
                .placement(position)
                .gap(6.)
                .label(name)
                .modal_wheel_outside(true)
                .on_close(move |s: &mut State| {
                    if s.visual.active_popup.as_ref() == Some(&close_identity) {
                        s.visual.active_popup = None;
                    }
                })
                .content_with(|| {
                    popover::raised(
                        self.k,
                        col().w(340.).max_h(520.).min_h(0.).padding(12.).child(
                            popover::fit_scroll(col().w_full().gap(8.).children(
                                self.guarded_children(
                                    children,
                                    &format!("{path}-popup"),
                                    LexicalFrame::PopupGuard {
                                        path: path.to_owned(),
                                    },
                                ),
                            )),
                        ),
                        10.,
                    )
                    .fill(c(PANEL))
                });
            let mut layers = Vec::new();
            let anchor =
                popup
                    .build(&mut layers)
                    .w_fit()
                    .on_visible(move |s: &mut State, visible, _| {
                        if !visible && s.visual.active_popup.as_ref() == Some(&visibility_identity)
                        {
                            s.visual.active_popup = None;
                        }
                    });
            layers.into_iter().fold(anchor, |owner, layer| {
                owner.portal(MESSAGE_POPUP_LAYER, layer)
            })
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_disclosure(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::Disclosure {
            var,
            title,
            indent,
            children,
            on_change,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let open = self
                .vars
                .get(var)
                .and_then(RuntimeValue::boolean)
                .ok_or("Disclosure requires boolean state")?;
            let event = self.control_event(var, on_change);
            let mut control = rune_kit::Collapsible::new(self.prop(title)?, open)
                .ghost()
                .arrow_always()
                .arrow_end()
                .on_toggle(move |s: &mut State| event.fire(s, RuntimeValue::Bool(!open)));
            if open {
                let elements = self.guarded_children(
                    children,
                    path,
                    LexicalFrame::ValueGuard {
                        var: var.clone(),
                        expected: RuntimeValue::Bool(true),
                    },
                );
                if *indent {
                    control = control.child(
                        col()
                            .w_full()
                            .pl(12.)
                            .gap(6.)
                            .border_sides([0., 0., 0., 1.], c(EDGE))
                            .children(elements),
                    );
                } else {
                    for child in elements {
                        control = control.child(child);
                    }
                }
            }
            control.build(self.k)
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_quiz(&self, n: &Node, path: &str, key: String) -> Result<El, String> {
        let Node::Quiz { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok(self.quiz(spec, path, &key))
    }

    #[inline(never)]
    fn render_switch(&self, n: &Node) -> Result<El, String> {
        let Node::Switch {
            var,
            label: caption,
            description,
            on_change,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let value = self
                .vars
                .get(var)
                .and_then(RuntimeValue::boolean)
                .ok_or("Switch requires boolean state")?;
            let event = self.control_event(var, on_change);
            let title = self.prop(caption)?;
            let description = self.prop(description)?;
            let control = rune_kit::Switch::new(value)
                .standard()
                .flat()
                .label(&title)
                .hide_label()
                .on_toggle(move |s: &mut State| event.fire(s, RuntimeValue::Bool(!value)))
                .build(self.k);
            row()
                .w_full()
                .items_center()
                .gap(12.)
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(2.)
                        .child(label(&title, 13., 500., INK))
                        .children(
                            (!description.is_empty()).then(|| label(description, 12., 400., MUTED)),
                        ),
                )
                .child(control)
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_field_feedback(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::FieldFeedback {
            field,
            row_id,
            children,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let report = self.form_report.ok_or("FieldFeedback requires a Form")?;
            let row = row_id
                .as_ref()
                .map(|id| {
                    self.value(id).and_then(|v| match v {
                        RuntimeValue::Text(s) => Ok(s),
                        _ => Err("FieldFeedback rowId requires text".into()),
                    })
                })
                .transpose()?;
            let feedback = report
                .fields
                .iter()
                .find(|f| &f.name == field)
                .map(|f| f.feedback(row.as_deref()));
            let ctx = Render { feedback, ..*self };
            let mut root = col()
                .w_full()
                .gap(4.)
                .children(ctx.children(children, path));
            if let Some(issues) = feedback {
                root = root.children(
                    issues
                        .iter()
                        .map(|issue| label(issue, 11., 450., "#e4bf87").wrap_anywhere()),
                );
            }
            root
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_form(&self, n: &Node, path: &str, key: String) -> Result<El, String> {
        let Node::Form {
            title,
            submit_label,
            fields,
            children,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let title_prop = title.clone();
            let title = self.prop(title)?;
            let report = dsl::form_report(fields, self.vars, &title);
            let mut root = crate::visual_style::card()
                .children((!title.is_empty()).then(|| label(&title, 16., 650., INK)))
                .children(
                    Render {
                        form_report: Some(&report),
                        feedback: None,
                        ..*self
                    }
                    .children(children, path),
                );
            let invalid = report
                .fields
                .iter()
                .filter(|f| f.first_issue().is_some())
                .count();
            if invalid > 0 {
                root = root.child(
                    label(
                        format!("{invalid} of {} fields need attention", report.fields.len()),
                        12.,
                        500.,
                        "#e4bf87",
                    )
                    .wrap_anywhere(),
                );
            } else if let Err(error) = &report.payload {
                root = root.child(label(error, 12., 400., "#e4bf87").wrap_anywhere());
            }
            let value_bytes = report
                .fields
                .iter()
                .filter_map(|f| f.value.as_ref())
                .map(|v| v.json.len())
                .sum::<usize>();
            let show_values = value_bytes <= 65536;
            let entries = col()
                .key(format!("{key}-preview"))
                .w_full()
                .gap(6.)
                .children(report.fields.iter().map(|f| {
                    let caption = if f.label == f.name {
                        f.name.clone()
                    } else {
                        format!("{} · {}", f.label, f.name)
                    };
                    let mut entry = col()
                        .key(format!("{key}-field-{}", f.name))
                        .w_full()
                        .gap(2.)
                        .child(
                            label(
                                caption,
                                11.,
                                550.,
                                if f.first_issue().is_none() {
                                    MUTED
                                } else {
                                    "#e4bf87"
                                },
                            )
                            .wrap_anywhere(),
                        );
                    if let Some(v) = f.value.as_ref().filter(|_| show_values) {
                        entry = entry.child(
                            text(&v.json)
                                .font(TextStyle::new(12., 400.).mono().lh(17.))
                                .color(c(INK))
                                .wrap_anywhere()
                                .selectable(true),
                        );
                    }
                    if !f.issues.is_empty() {
                        entry = entry.children(
                            f.issues
                                .iter()
                                .map(|issue| label(issue, 11., 450., "#e4bf87").wrap_anywhere()),
                        );
                    }
                    entry = entry.children(f.row_issues.iter().flat_map(|(id, issues)| {
                        issues.iter().map(move |issue| {
                            label(format!("{id}: {issue}"), 11., 450., "#e4bf87").wrap_anywhere()
                        })
                    }));
                    entry
                }));
            let preview_bytes = value_bytes
                + report
                    .fields
                    .iter()
                    .map(|f| {
                        f.label.len()
                            + f.name.len()
                            + f.issues.iter().map(String::len).sum::<usize>()
                            + f.row_issues
                                .iter()
                                .map(|(id, issues)| {
                                    issues
                                        .iter()
                                        .map(|issue| id.len() + issue.len() + 2)
                                        .sum::<usize>()
                                })
                                .sum::<usize>()
                    })
                    .sum::<usize>();
            let long = preview_bytes > 512
                || report.fields.len() > 5
                || invalid > 2
                || report.payload.as_ref().is_ok_and(|p| p.len() > 512);
            let body = if long {
                entries.max_h(220.).scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
            } else {
                entries
            };
            let mut panel = col()
                .w_full()
                .padding(10.)
                .radius(8.)
                .fill(c(crate::visual_style::PANEL))
                .gap(6.)
                .child(label(
                    if report.payload.is_ok() {
                        "Submission preview"
                    } else {
                        "Field validation"
                    },
                    11.,
                    550.,
                    MUTED,
                ));
            if !show_values {
                panel = panel.child(label("Values exceed preview size limit", 11., 400., MUTED));
            }
            if !report.fields.is_empty() {
                root = root.child(panel.child(body));
            }
            let projection = report.into_projection();
            let agent = self.agent.to_owned();
            let ready = projection.is_ok();
            let revision = projection
                .as_ref()
                .map(dsl::FormProjection::revision)
                .unwrap_or_else(|_| "invalid".into());
            let event = FormEvent {
                scope: self.scope,
                context: self.event_context(&dsl::ChangeHandler::default()),
                title: title_prop,
                fields: fields.clone(),
                preview: projection.ok(),
            };
            let button = rune_kit::Button::new(self.prop(submit_label)?)
                .variant(rune_kit::ButtonVariant::Contrast)
                .control_size(rune_kit::ControlSize::ExtraLarge)
                .disabled(!ready)
                .on_press(move |s: &mut State| match event.checked_payload(s) {
                    Ok(msg) => s.send_visual(&agent, &msg),
                    Err(error) => s.visual_error(error),
                })
                .build(self.k)
                .key(format!("{key}-submit-{revision}"))
                .radius(10.)
                .w_fit();
            root.child(
                row()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap(8.)
                    .flex_wrap()
                    .child(label(
                        "Sends selected fields to the agent",
                        11.,
                        400.,
                        MUTED,
                    ))
                    .child(button),
            )
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_metrics(&self, n: &Node) -> Result<El, String> {
        let Node::Metrics { items } = n else {
            unreachable!("node dispatch")
        };
        let out = {
            let items = crate::visual_items::metrics(items, self.vars)?;
            let mut root = col().w_full().auto_fit_columns(112.).gap(12.);
            if items.is_empty() {
                return Ok(col().w_full().child(label(
                    "No data for this selection",
                    12.,
                    400.,
                    MUTED,
                )));
            }
            for m in items {
                root = root.child(self.metric(&m.label, &m.value, &m.unit, m.tone).min_w(0.));
            }
            root
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_bars(&self, n: &Node, path: &str, key: String) -> Result<El, String> {
        let Node::Bars { title, items } = n else {
            unreachable!("node dispatch")
        };
        let out = {
            let mut chart = BarChart::new(&key)
                .label(self.prop(title)?)
                .stacked_labels()
                .color(crate::visual_style::chart_color(0));
            let items = crate::visual_items::bars(items, self.vars, 32)?;
            if items.is_empty() {
                return Ok(self
                    .panel()
                    .child(label(self.prop(title)?, 14., 600., INK))
                    .child(label("No data for this selection", 12., 400., MUTED)));
            }
            let revision = Some(crate::visual_items::bar_revision(&items));
            for item in items {
                let ink = item.ink(crate::visual_style::chart_color(0));
                chart = chart.bar_colored(item.name, item.value as f32, ink);
            }
            let sk = self.scope;
            let p = path.to_owned();
            let hovered = self
                .state
                .visual
                .hover
                .get(&(sk, p.clone()))
                .and_then(|sample| sample.index_for(revision));
            self.panel()
                .child(label(self.prop(title)?, 14., 600., INK))
                .child(
                    chart
                        .hovered(hovered)
                        .on_hover(move |s: &mut State, i| {
                            let k = (sk, p.clone());
                            if let Some(i) = i {
                                s.visual.hover.insert(
                                    k,
                                    crate::visual_items::HoverSample {
                                        projection: revision,
                                        index: i,
                                    },
                                );
                            } else {
                                s.visual.hover.remove(&k);
                            }
                        })
                        .build(self.k),
                )
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_line_chart(&self, n: &Node, path: &str, key: String) -> Result<El, String> {
        let Node::LineChart {
            title,
            labels,
            series,
            height,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let height = crate::numeric_prop::Rule::Inclusive(80., 360.).resolve(
                height,
                self.vars,
                "LineChart height",
            )? as f32;
            let data = crate::visual_items::LineData::resolve(labels, series, self.vars)?;
            let title = self.prop(title)?;
            let panel = self
                .panel()
                .children((!title.is_empty()).then(|| label(&title, 14., 600., INK)));
            if data.labels.is_empty() || data.series.is_empty() {
                return Ok(panel.child(col().w_full().h(height).center().child(label(
                    "No data for this selection",
                    12.,
                    400.,
                    MUTED,
                ))));
            }
            let revision = Some(data.revision());
            let mut chart = rune_kit::LineChart::new(&key)
                .label(title)
                .labels(data.labels)
                .height(height)
                .adaptive_legend();
            for (i, item) in data.series.into_iter().enumerate() {
                let ink = item.ink(crate::visual_style::chart_color(i));
                chart = chart.series_colored(item.name, item.value, ink);
            }
            let sk = self.scope;
            let p = path.to_owned();
            let hovered = self
                .state
                .visual
                .hover
                .get(&(sk, p.clone()))
                .and_then(|sample| sample.index_for(revision));
            panel.child(
                chart
                    .hovered(hovered)
                    .on_hover(move |s: &mut State, i| {
                        let k = (sk, p.clone());
                        if let Some(i) = i {
                            s.visual.hover.insert(
                                k,
                                crate::visual_items::HoverSample {
                                    projection: revision,
                                    index: i,
                                },
                            );
                        } else {
                            s.visual.hover.remove(&k);
                        }
                    })
                    .build(self.k),
            )
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_table(&self, n: &Node) -> Result<El, String> {
        let Node::Table {
            columns,
            rows,
            tones,
            style,
            weights,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let rows = rows
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|x| self.value(x))
                        .collect::<Result<Vec<_>, _>>()
                })
                .collect::<Result<Vec<_>, _>>()?;
            crate::layout_ui::table(
                columns
                    .iter()
                    .map(|x| self.prop(x))
                    .collect::<Result<Vec<_>, _>>()?,
                rows,
                tones,
                weights,
                *style,
            )
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_progress(&self, n: &Node) -> Result<El, String> {
        let Node::Progress {
            label: caption,
            value,
            max,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let v = self.value(value)?.num().ok_or("Expected number")?;
            let max =
                crate::numeric_prop::Rule::Positive.resolve(max, self.vars, "Progress max")?;
            let ratio = (v / max).clamp(0., 1.);
            let frac = ratio as f32;
            col()
                .w_full()
                .gap(7.)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(label(self.prop(caption)?, 12., 500., MUTED))
                        .child(label(format!("{:.2}%", ratio * 100.), 12., 600., INK)),
                )
                .child(
                    row()
                        .w_full()
                        .h(6.)
                        .radius(3.)
                        .fill(c(EDGE))
                        .children(
                            (frac > 0.)
                                .then(|| col().grow(frac).h_full().radius(3.).fill(c(ACCENT))),
                        )
                        .children((frac < 1.).then(|| col().grow(1. - frac))),
                )
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_slider(&self, n: &Node, key: String) -> Result<El, String> {
        let Node::Slider {
            var,
            label: caption,
            min,
            max,
            step,
            on_change,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let value = self
                .vars
                .get(var)
                .and_then(RuntimeValue::num)
                .ok_or("Slider requires a numeric state variable")?;
            let range = crate::numeric_prop::SliderRange::resolve(min, max, step, self.vars)?;
            let event = SliderEvent {
                control: ControlEvent {
                    scope: self.scope,
                    variable: var.to_owned(),
                    target: self.binding(var),
                    extra: Some(std::rc::Rc::new(self.event_context(on_change))),
                },
                props: std::rc::Rc::new([min.clone(), max.clone(), step.clone()]),
                rendered: range,
            };
            let caption = self.prop(caption)?;
            let reactive = [min, max, step].iter().any(|e| !matches!(e, Expr::Lit(_)));
            let native_key = if reactive {
                format!(
                    "{key}-range-{:016x}-{:016x}-{:016x}",
                    range.min.to_bits(),
                    range.max.to_bits(),
                    range.step.to_bits()
                )
            } else {
                key.clone()
            };
            let control = rune_kit::Slider::new(native_key, range.native_value(value))
                .range(range.min as f32..=range.max as f32)
                .step(range.step as f32)
                .fill()
                .control_size(rune_kit::ControlSize::Regular)
                .label(&caption)
                .hide_label()
                .value_text(RuntimeValue::Num(value).display())
                .on_change(move |s: &mut State, x, _| event.fire(s, x))
                .build(self.k);
            col()
                .w_full()
                .gap(4.)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(8.)
                        .child(label(caption, 13., 500., INK).grow(1.).min_w(0.))
                        .child(
                            label(RuntimeValue::Num(value).display(), 13., 600., INK)
                                .w_fit()
                                .shrink(),
                        ),
                )
                .child(if reactive {
                    col().key(key).w_full().child(control)
                } else {
                    control
                })
                .children((!range.contains(value)).then(|| {
                    label(
                        format!(
                            "Current value is outside [{}, {}]. Choose a new value.",
                            range.min, range.max
                        ),
                        11.,
                        400.,
                        MUTED,
                    )
                }))
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_checkbox(&self, n: &Node) -> Result<El, String> {
        let Node::Checkbox {
            var,
            label: caption,
            on_change,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let value = self
                .vars
                .get(var)
                .and_then(RuntimeValue::boolean)
                .ok_or("Checkbox requires a boolean state variable")?;
            let event = self.control_event(var, on_change);
            rune_kit::Checkbox::new(value)
                .label(self.prop(caption)?)
                .on_toggle(move |s: &mut State| event.fire(s, RuntimeValue::Bool(!value)))
                .build(self.k)
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_input(&self, n: &Node, key: String) -> Result<El, String> {
        let Node::Input {
            var,
            label: caption,
            placeholder,
            on_change,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let Some(RuntimeValue::Text(value)) = self.vars.get(var) else {
                return Err("Input requires a text state variable".into());
            };
            let (sc, v) = (self.scope, self.binding(var));
            let initial = TextEdit::new(value);
            let edit = self
                .state
                .visual
                .edits
                .get(&(sc, v.clone()))
                .unwrap_or(&initial);
            let event = self.control_event(var, on_change);
            let default = self
                .defaults
                .get(var)
                .and_then(|v| match v {
                    RuntimeValue::Text(t) => Some(t.clone()),
                    _ => None,
                })
                .ok_or("Input binding has no text default")?;
            let edit_default = RuntimeValue::Text(default.clone());
            let issues = self.feedback.unwrap_or_default();
            let field = text_input(edit, TextStyle::new(14., 400.).lh(21.))
                .max_len(1024)
                .on_input_change(move |s: &mut State, _| event.commit_text_edit(s, &default));
            col()
                .w_full()
                .gap(5.)
                .child(label(self.prop(caption)?, 12., 500., MUTED))
                .child(
                    field
                        .key(key)
                        .label(self.prop(caption)?)
                        .w_full()
                        .padding(10.)
                        .radius(8.)
                        .fill(c(BG))
                        .border(1., c(if issues.is_empty() { EDGE } else { "#e4bf87" }))
                        .invalid(!issues.is_empty())
                        .description(issues.join("\n"))
                        .color(c(INK))
                        .placeholder(self.prop(placeholder)?, c(MUTED))
                        .on_edit(move |s: &mut State| {
                            let stored = s.visual.bound_value(sc, &v, &edit_default).display();
                            s.visual
                                .edits
                                .entry((sc, v.clone()))
                                .or_insert_with(|| TextEdit::new(&stored))
                        }),
                )
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_button(&self, n: &Node) -> Result<El, String> {
        let Node::Button {
            label: caption,
            action,
            tone,
            disabled,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let sc = self.scope;
            let caption = self.prop(caption)?;
            let disabled_expr = disabled;
            let disabled = match disabled_expr {
                Some(e) => self
                    .value(e)?
                    .boolean()
                    .ok_or("Button disabled requires boolean")?,
                None => false,
            };
            let tone = tone.unwrap_or(match action {
                Action::Send { .. } => ButtonTone::Primary,
                Action::Reset => ButtonTone::Quiet,
                Action::Set { .. }
                | Action::Batch { .. }
                | Action::EditCollection { .. }
                | Action::Transaction { .. } => ButtonTone::Secondary,
            });
            let variant = match tone {
                ButtonTone::Primary => rune_kit::ButtonVariant::Contrast,
                ButtonTone::Secondary => rune_kit::ButtonVariant::Outline,
                ButtonTone::Quiet => rune_kit::ButtonVariant::GhostMuted,
            };
            let button = |caption: String| {
                rune_kit::Button::new(caption)
                    .variant(variant)
                    .control_size(rune_kit::ControlSize::Large)
                    .disabled(disabled)
            };
            match action {
                Action::Set { .. }
                | Action::Batch { .. }
                | Action::EditCollection { .. }
                | Action::Transaction { .. } => {
                    use crate::collection::EditStep;
                    let (values, edits) = match action {
                        Action::Set { var, value } => {
                            (BTreeMap::from([(var.clone(), value.clone())]), vec![])
                        }
                        Action::Batch { values } => (values.clone(), vec![]),
                        Action::EditCollection { dataset, edit } => (
                            BTreeMap::new(),
                            vec![EditStep {
                                dataset: dataset.clone(),
                                edit: edit.clone(),
                            }],
                        ),
                        Action::Transaction { values, edits } => (values.clone(), edits.clone()),
                        _ => unreachable!(),
                    };
                    let mut ctx = self.event_context(&dsl::ChangeHandler { values, edits });
                    if let Some(condition) = disabled_expr {
                        ctx.lexical.push(LexicalFrame::Guard {
                            condition: condition.clone(),
                            expected: false,
                        });
                    }
                    let preview = ctx.resolve_mutation(self.vars).and_then(|(values, edits)| {
                        let mutation =
                            self.state
                                .visual
                                .stage_mutation(sc, values, self.datasets, &edits)?;
                        let budget = self
                            .preview_budget
                            .get_or_init(|| PreviewBudget::new(&self.state.visual, sc))
                            .as_ref()
                            .map_err(Clone::clone)?;
                        budget.validate(&mutation.vars, &mutation.collections)
                    });
                    match preview {
                        Ok(()) => button(caption)
                            .on_press(move |s: &mut State| {
                                let result = ctx
                                    .current(s, sc)
                                    .and_then(|vars| ctx.resolve_mutation(&vars))
                                    .and_then(|(values, edits)| {
                                        let Node::Document { datasets, .. } = ctx.plan.root()
                                        else {
                                            return s.visual.commit_mutation(
                                                sc,
                                                values,
                                                &Datasets::new(),
                                                &edits,
                                            );
                                        };
                                        s.visual.commit_mutation(sc, values, datasets, &edits)
                                    });
                                if let Err(error) = result {
                                    s.visual_error(error);
                                }
                            })
                            .build(self.k)
                            .radius(10.)
                            .w_fit(),
                        Err(reason) => button(caption)
                            .disabled(true)
                            .help(reason)
                            .build(self.k)
                            .radius(10.)
                            .w_fit(),
                    }
                }
                Action::Reset => button(caption)
                    .on_press(move |s: &mut State| s.visual.reset(sc))
                    .build(self.k)
                    .radius(10.)
                    .w_fit(),
                Action::Send { message } => {
                    let preview = self.string(message);
                    if preview.trim().is_empty() || preview.len() > 65536 {
                        return Err("Invalid outgoing message".into());
                    }
                    let agent = self.agent.to_owned();
                    let send = preview.clone();
                    let button = button(format!("{caption}  ↗"))
                        .help(format!("Send to agent: {preview}"))
                        .on_press(move |s: &mut State| s.send_visual(&agent, &send))
                        .build(self.k)
                        .radius(18.)
                        .w_fit();
                    col()
                        .w_fit()
                        .max_w(340.)
                        .items_end()
                        .gap(4.)
                        .child(button)
                        .child(
                            label(format!("To agent: {preview}"), 10.5, 400., MUTED)
                                .selectable(true),
                        )
                }
            }
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_if(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::If {
            condition,
            then,
            otherwise,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let b = self
                .value(condition)?
                .boolean()
                .ok_or("Condition must be boolean")?;
            let branch = if b { then } else { otherwise };
            col().w_full().gap(8.).children(self.guarded_children(
                branch,
                &format!("{path}-{b}"),
                LexicalFrame::Guard {
                    condition: condition.clone(),
                    expected: b,
                },
            ))
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_plot(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::Plot {
            title,
            x_label,
            y_label,
            domain,
            series,
            height,
        } = n
        else {
            unreachable!("node dispatch")
        };
        Ok(crate::plot::render_plot(
            self.scope,
            path,
            self.vars,
            &self.state.visual,
            &self.prop(title)?,
            &self.prop(x_label)?,
            &self.prop(y_label)?,
            crate::numeric_prop::domain(domain, self.vars)?,
            series,
            crate::numeric_prop::Rule::Inclusive(120., 360.).resolve(
                height,
                self.vars,
                "Plot height",
            )? as f32,
        )?)
    }

    #[inline(never)]
    fn render_heatmap(&self, n: &Node) -> Result<El, String> {
        let Node::Heatmap {
            title,
            x_label,
            y_label,
            x_domain,
            y_domain,
            value,
            resolution,
            height,
        } = n
        else {
            unreachable!("node dispatch")
        };
        Ok(crate::plot::render_heatmap(
            self.vars,
            &self.prop(title)?,
            &self.prop(x_label)?,
            &self.prop(y_label)?,
            crate::numeric_prop::domain(x_domain, self.vars)?,
            crate::numeric_prop::domain(y_domain, self.vars)?,
            value,
            *resolution,
            crate::numeric_prop::Rule::Inclusive(120., 360.).resolve(
                height,
                self.vars,
                "Plot height",
            )? as f32,
        )?)
    }

    #[inline(never)]
    fn render_image(&self, n: &Node) -> Result<El, String> {
        let Node::Image {
            source,
            alt,
            caption,
            height,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let image = crate::inline_image::load(source)
                .ok_or("Only bounded PNG/JPEG/WebP data URLs are supported")?;
            let mut root = col().w_full().gap(6.);
            if let Some(err) = image.error() {
                return Err(err.to_string());
            }
            root = root.child(
                col()
                    .w_full()
                    .h(*height)
                    .radius(10.)
                    .fill(c(BG))
                    .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
                    .role("image")
                    .label(alt.clone()),
            );
            if !caption.is_empty() {
                root = root.child(label(caption, 12., 400., MUTED));
            }
            root
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_scene(&self, n: &Node) -> Result<El, String> {
        let Node::Scene {
            width,
            height,
            marks,
        } = n
        else {
            unreachable!("node dispatch")
        };
        let out = {
            let mut shape = Shape::new();
            for mark in marks {
                shape = self.mark(shape, mark)?;
            }
            self.panel().child(
                canvas(shape.view_box(*width, *height))
                    .w_full()
                    .max_w(*width)
                    .aspect_ratio(*width / *height)
                    .fill(c(BG))
                    .radius(8.),
            )
        };
        Ok(out)
    }

    #[inline(never)]
    fn render_typography(&self, n: &Node) -> Result<El, String> {
        let Node::Typography { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok(crate::layout_ui::typography(spec, self.string(&spec.text))?)
    }

    #[inline(never)]
    fn render_segment_bar(&self, n: &Node) -> Result<El, String> {
        let Node::SegmentBar { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok(crate::layout_ui::segments(spec, self.vars)?)
    }

    #[inline(never)]
    fn render_file_tree(&self, n: &Node, key: String) -> Result<El, String> {
        let Node::FileTree { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok(crate::workspace_ui::tree(
            spec, self.scope, &key, self.state,
        )?)
    }

    #[inline(never)]
    fn render_diff(&self, n: &Node, key: String) -> Result<El, String> {
        let Node::Diff { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok(crate::workspace_ui::diff(
            spec, self.scope, &key, self.state,
        )?)
    }

    #[inline(never)]
    fn render_image_comparison(&self, n: &Node) -> Result<El, String> {
        let Node::ImageComparison { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok({ crate::image_comparison_ui::render(spec, self.scope, self.state, self.k) })
    }

    #[inline(never)]
    fn render_icon(&self, n: &Node) -> Result<El, String> {
        let Node::Icon { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok(crate::layout_ui::icon(spec))
    }

    #[inline(never)]
    fn render_benchmark(&self, n: &Node) -> Result<El, String> {
        let Node::Benchmark { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok(crate::workspace_ui::benchmark(spec, self.vars)?)
    }

    #[inline(never)]
    fn render_text(&self, n: &Node) -> Result<El, String> {
        let Node::Text { text, tone } = n else {
            unreachable!("node dispatch")
        };
        Ok(visual_text(self.string(text), tone.as_deref()))
    }

    #[inline(never)]
    fn render_computed_text(&self, n: &Node) -> Result<El, String> {
        let Node::ComputedText { value, tone } = n else {
            unreachable!("node dispatch")
        };
        Ok({ visual_text(self.value(value)?.display(), tone.as_deref()) })
    }

    #[inline(never)]
    fn render_divider(&self) -> Result<El, String> {
        Ok(col().w_full().h(1.).fill(c(EDGE)))
    }

    #[inline(never)]
    fn render_badge(&self, n: &Node) -> Result<El, String> {
        let Node::Badge { text, tone } = n else {
            unreachable!("node dispatch")
        };
        Ok({
            let (ink, bg) = status_colors(*tone);
            col()
                .w_fit()
                .radius(12.)
                .px(9.)
                .py(3.)
                .fill(c(bg))
                .child(label(self.string(text), 11., 550., ink))
        })
    }

    #[inline(never)]
    fn render_waterfall(&self, n: &Node) -> Result<El, String> {
        let Node::Waterfall { title, items, unit } = n else {
            unreachable!("node dispatch")
        };
        Ok({
            let values = items
                .iter()
                .map(|i| {
                    Ok((
                        self.prop(&i.label)?,
                        self.value(&i.value)?.num().ok_or("Expected number")?,
                    ))
                })
                .collect::<Result<Vec<_>, String>>()?;
            crate::plot::render_waterfall(&self.prop(title)?, &values, unit)?
        })
    }

    #[inline(never)]
    fn render_flowchart(&self, n: &Node, key: String) -> Result<El, String> {
        let Node::Flowchart { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok(crate::spatial_ui::render_flow(
            spec,
            self.scope,
            self.vars,
            &key,
            spec.selection.as_ref().map(|var| self.binding(var)),
        )?)
    }

    #[inline(never)]
    fn render_surface3d(&self, n: &Node) -> Result<El, String> {
        let Node::Surface3d { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok(crate::spatial_ui::render_surface(spec, self.vars)?)
    }

    #[inline(never)]
    fn render_choice_cards(&self, n: &Node, key: String) -> Result<El, String> {
        let Node::ChoiceCards { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok(self.choice_cards(spec, &key))
    }

    #[inline(never)]
    fn render_radio(&self, n: &Node, key: String) -> Result<El, String> {
        let Node::Radio {
            var,
            label,
            options,
            on_change,
        } = n
        else {
            unreachable!("node dispatch")
        };
        Ok(self.choice_control(var, label, options, on_change, &key, true)?)
    }

    #[inline(never)]
    fn render_donut(&self, n: &Node) -> Result<El, String> {
        let Node::Donut { title, items } = n else {
            unreachable!("node dispatch")
        };
        Ok({
            let values = crate::visual_items::bars(items, self.vars, 8)?;
            if values.is_empty() {
                return Ok(self
                    .panel()
                    .child(label(self.prop(title)?, 14., 600., INK))
                    .child(label("No data for this selection", 12., 400., MUTED)));
            }
            crate::plot::render_donut(&self.prop(title)?, &values)?
        })
    }

    #[inline(never)]
    fn render_parametric(&self, n: &Node) -> Result<El, String> {
        let Node::Parametric {
            title,
            x_label,
            y_label,
            domain,
            series,
            height,
        } = n
        else {
            unreachable!("node dispatch")
        };
        Ok(crate::plot::render_parametric(
            self.vars,
            &self.prop(title)?,
            &self.prop(x_label)?,
            &self.prop(y_label)?,
            crate::numeric_prop::domain(domain, self.vars)?,
            series,
            crate::numeric_prop::Rule::Inclusive(120., 360.).resolve(
                height,
                self.vars,
                "Plot height",
            )? as f32,
        )?)
    }

    #[inline(never)]
    fn render_value(&self, n: &Node) -> Result<El, String> {
        let Node::Value {
            label: caption,
            value,
            unit,
            tone,
        } = n
        else {
            unreachable!("node dispatch")
        };
        Ok(self.metric(
            &self.prop(caption)?,
            &self.value(value)?.display(),
            unit,
            *tone,
        ))
    }

    #[inline(never)]
    fn render_select(&self, n: &Node, key: String) -> Result<El, String> {
        let Node::Select {
            var,
            label,
            options,
            on_change,
        } = n
        else {
            unreachable!("node dispatch")
        };
        Ok(self.choice_control(var, label, options, on_change, &key, false)?)
    }

    #[inline(never)]
    fn render_graphics(&self, n: &Node, path: &str) -> Result<El, String> {
        let Node::Graphics { spec } = n else {
            unreachable!("node dispatch")
        };
        Ok(crate::graphics::render(
            spec,
            self.scope,
            path,
            self.vars,
            &self.state.visual,
            (spec.simulation.is_none()
                && spec
                    .all_shapes()
                    .any(|p| p.selectable || !p.on_click.is_empty()))
            .then(|| self.event_context(&dsl::ChangeHandler::default())),
        )?)
    }
}
