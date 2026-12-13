part of '../ondevice_guard.dart';

/// One coordinator for all forms below this widget. Use a stable config instance.
class GuardScope extends StatefulWidget {
  const GuardScope({super.key, required this.config, required this.child});
  final GuardConfig config;
  final Widget child;
  static Future<GuardService> of(BuildContext context) {
    final scope = context.dependOnInheritedWidgetOfExactType<_GuardProvider>();
    if (scope == null) throw FlutterError('GuardScope is required.');
    return scope.service;
  }

  @override
  State<GuardScope> createState() => _GuardScopeState();
}

class _GuardScopeState extends State<GuardScope> {
  late Future<GuardService> _service;

  Future<GuardService> _open(
    GuardConfig config, [
    Future<GuardService>? previous,
  ]) async {
    if (previous != null) await _disposeService(previous);
    return GuardService.create(config: config);
  }

  void _replace([Future<GuardService>? previous]) {
    _service = _open(widget.config, previous);
    // Creation failure stays observable by every reader of the original future.
    _service.ignore();
  }

  Future<void> _disposeService(Future<GuardService> service) async {
    try {
      await (await service).close();
    } catch (_) {
      /* No host exception text in logs. */
    }
  }

  @override
  void initState() {
    super.initState();
    _replace();
  }

  @override
  void didUpdateWidget(GuardScope oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(oldWidget.config, widget.config)) _replace(_service);
  }

  @override
  void dispose() {
    unawaited(_disposeService(_service));
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => _GuardProvider(
    service: _service,
    config: widget.config,
    child: widget.child,
  );
}

class _GuardProvider extends InheritedWidget {
  const _GuardProvider({
    required this.service,
    required this.config,
    required super.child,
  });
  final Future<GuardService> service;
  final GuardConfig config;
  @override
  bool updateShouldNotify(_GuardProvider oldWidget) =>
      service != oldWidget.service;
}

/// Bind an externally owned input. Exemption still enforces mandatory packs.
final class GuardField {
  const GuardField(
    this.controller, {
    this.profile,
    this.add = const [],
    this.trigger,
    this.debounce,
    this.message,
    this.focusNode,
    this.exempt = false,
  });
  final TextEditingController controller;
  final String? profile;
  final List<GuardPack> add;
  final GuardTrigger? trigger;
  final Duration? debounce;
  final String? message;
  final FocusNode? focusNode;
  final bool exempt;
}

class GuardForm extends StatefulWidget {
  const GuardForm({
    super.key,
    this.defaultProfile,
    this.trigger,
    this.fields = const {},
    this.expectedFields,
    this.formKey,
    required this.builder,
  });
  final String? defaultProfile;
  final GuardTrigger? trigger;
  final Map<String, GuardField> fields;
  final Set<String>? expectedFields;
  final GlobalKey<FormState>? formKey;
  final Widget Function(BuildContext context, GuardFormController form) builder;
  @override
  State<GuardForm> createState() => _GuardFormState();
}

class _FormProvider extends InheritedWidget {
  const _FormProvider({required this.form, required super.child});
  final GuardFormController form;
  @override
  bool updateShouldNotify(_FormProvider oldWidget) => true;
}

class _GuardFormState extends State<GuardForm> {
  final _key = GlobalKey<FormState>();
  late final GuardFormController form = GuardFormController._(this);
  late _GuardProvider scope;
  void setStateSafely() {
    if (!mounted) return;
    if (WidgetsBinding.instance.schedulerPhase ==
        SchedulerPhase.persistentCallbacks) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) setState(() {});
      });
    } else {
      setState(() {});
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final provider = context
        .dependOnInheritedWidgetOfExactType<_GuardProvider>();
    if (provider == null) throw FlutterError('GuardForm requires GuardScope.');
    scope = provider;
    form._reset();
    form._external(const {}, widget.fields);
  }

  @override
  void didUpdateWidget(GuardForm oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.defaultProfile != widget.defaultProfile ||
        oldWidget.trigger != widget.trigger ||
        !setEquals(oldWidget.expectedFields, widget.expectedFields) ||
        oldWidget.formKey != widget.formKey) {
      form._reset();
    }
    form._external(oldWidget.fields, widget.fields);
  }

  @override
  void dispose() {
    form._dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => _FormProvider(
    form: form,
    child: Form(
      key: widget.formKey ?? _key,
      child: Builder(
        builder: (context) => Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Flexible(fit: FlexFit.loose, child: widget.builder(context, form)),
            if (form.error != null)
              Semantics(
                liveRegion: true,
                child: Text(
                  form.error!,
                  style: TextStyle(color: Theme.of(context).colorScheme.error),
                ),
              ),
          ],
        ),
      ),
    ),
  );
}

class _Entry {
  _Entry(this.field, this.owner, this.name, this.form)
    : _value = field.controller.value {
    field.controller.addListener(_changed);
    field.focusNode?.addListener(_focused);
  }
  final GuardField field;
  final Object owner;
  final String name;
  final GuardFormController form;
  TextEditingValue _value;
  int revision = 0;
  Timer? timer;
  GuardCheck? active;
  String? error;
  GuardTrigger get trigger =>
      field.trigger ??
      form._state.widget.trigger ??
      form._state.scope.config.trigger;
  void cancel() {
    revision++;
    timer?.cancel();
    final job = active;
    active = null;
    if (job != null) unawaited(_cancelQuietly(job));
  }

  void _changed() {
    final next = field.controller.value;
    if (_value.text == next.text && _value.composing == next.composing) return;
    _value = next;
    cancel();
    form._generation++;
    if (error != null || form.error != null) {
      error = null;
      form.error = null;
      form._notify();
    }
    if (trigger == GuardTrigger.live && next.composing.isCollapsed) {
      timer = Timer(
        field.debounce ?? form._state.scope.config.debounce,
        () => unawaited(form.check(name)),
      );
    }
  }

  void _focused() {
    if (field.focusNode?.hasFocus == false) blur();
  }

  void blur() {
    if (trigger == GuardTrigger.onBlur ||
        trigger == GuardTrigger.onBlurAndSubmit) {
      unawaited(form.check(name));
    }
  }

  void dispose() {
    cancel();
    field.controller.removeListener(_changed);
    field.focusNode?.removeListener(_focused);
  }
}

/// Obtained from GuardForm.builder. Controllers created here are owned by the form.
final class GuardFormController {
  GuardFormController._(this._state);
  final _GuardFormState _state;
  final _entries = <String, _Entry>{};
  final _owned = <String, TextEditingController>{};
  final _externalOwner = Object();
  int _generation = 0;
  bool _disposed = false;
  bool _submitting = false;
  bool _invalidDeclaration = false;
  bool get submitting => _submitting;
  String? error;
  String? errorFor(String name) => _entries[name]?.error;
  void _notify() {
    if (!_disposed && _state.mounted) _state.setStateSafely();
  }

  void _reset() {
    _generation++;
    for (final e in _entries.values) {
      e.cancel();
      e.error = null;
    }
    error = null;
  }

  TextEditingController controller(
    String name, {
    String? profile,
    List<GuardPack> add = const [],
    GuardTrigger? trigger,
    Duration? debounce,
    String? message,
    FocusNode? focusNode,
    bool exempt = false,
  }) {
    final value = _owned.putIfAbsent(name, () => TextEditingController());
    _bind(
      name,
      GuardField(
        value,
        profile: profile,
        add: add,
        trigger: trigger,
        debounce: debounce,
        message: message,
        focusNode: focusNode,
        exempt: exempt,
      ),
      this,
    );
    return value;
  }

  void _external(Map<String, GuardField> old, Map<String, GuardField> fields) {
    for (final key in old.keys.where((key) => !fields.containsKey(key))) {
      _remove(key, _externalOwner);
    }
    fields.forEach((key, f) => _bind(key, f, _externalOwner));
  }

  void _bind(String name, GuardField field, Object owner) {
    if (_disposed ||
        name.isEmpty ||
        name.length > 128 ||
        (field.exempt && (field.profile != null || field.add.isNotEmpty))) {
      _invalidDeclaration = true;
      throw FlutterError('Invalid guard field declaration.');
    }
    final previous = _entries[name];
    if (previous != null) {
      if (!identical(owner, previous.owner)) {
        _invalidDeclaration = true;
        throw FlutterError('Duplicate guard field.');
      }
      final old = previous.field;
      if (old.controller == field.controller &&
          old.profile == field.profile &&
          old.trigger == field.trigger &&
          old.message == field.message &&
          old.exempt == field.exempt &&
          old.debounce == field.debounce &&
          old.focusNode == field.focusNode &&
          listEquals(old.add, field.add)) {
        return;
      }
      previous.dispose();
    }
    _generation++;
    _entries[name] = _Entry(field, owner, name, this);
  }

  void _remove(String name, Object owner) {
    if (!identical(_entries[name]?.owner, owner)) return;
    _generation++;
    _entries.remove(name)?.dispose();
  }

  /// Remove a controller created by this form when a dynamic row is deleted.
  void remove(String name) {
    _remove(name, this);
    _owned.remove(name)?.dispose();
  }

  Future<bool> _check(
    _Entry e,
    String text, {
    required bool preview,
    required bool Function() current,
  }) async {
    final field = e.field;
    if (!field.controller.value.composing.isCollapsed) return false;
    try {
      final service = await _state.scope.service;
      if (!current()) return false;
      if (field.exempt && service.config.mandatoryPacks.isEmpty) return true;
      final plan = service._resolve(
        field.exempt ? null : field.profile ?? _state.widget.defaultProfile,
        field.add,
        field.exempt,
      );
      final report = await service._schedule(
        text,
        plan,
        preview: preview,
        current: current,
        onStart: (job) {
          if (current()) e.active = job;
        },
      );
      if (!current()) return false;
      e.active = null;
      e.error = report.canSubmit
          ? null
          : report.status == GuardStatus.complete
          ? field.message ?? 'Remove sensitive information and try again.'
          : 'Check incomplete. Please retry.';
      return report.canSubmit;
    } catch (_) {
      if (current()) e.error = 'Unable to check this field. Please retry.';
      return false;
    }
  }

  /// Advisory check only. Submission always evaluates a fresh immutable generation.
  Future<bool> check(String name) async {
    final e = _entries[name];
    if (_disposed || _submitting || e == null) return false;
    e.cancel();
    final revision = e.revision;
    bool current() => !_disposed && !_submitting && revision == e.revision;
    final ok = await _check(
      e,
      e.field.controller.text,
      preview: true,
      current: current,
    );
    if (!current()) return false;
    _notify();
    return ok;
  }

  Future<bool> submit({
    required FutureOr<void> Function(Map<String, String>) onReady,
  }) async {
    if (_submitting || _disposed) return false;
    _submitting = true;
    _reset();
    _notify();
    try {
      if ((_state.widget.formKey ?? _state._key).currentState?.validate() !=
          true) {
        return false;
      }
      final expected = _state.widget.expectedFields;
      if (_invalidDeclaration ||
          _entries.isEmpty ||
          (expected != null && !setEquals(expected, _entries.keys.toSet()))) {
        error = 'Some required fields are unavailable.';
        return false;
      }
      final version = _generation;
      bool current() =>
          !_disposed && !_invalidDeclaration && version == _generation;
      late final Map<String, String> values;
      late final GuardService service;
      try {
        service = await _state.scope.service;
        if (!current()) return false;
        values = service._capture(
          _entries.map((k, v) => MapEntry(k, v.field.controller.text)),
        );
      } catch (_) {
        error = 'Cannot prepare the form. Check the input size and try again.';
        return false;
      }
      for (final pair in values.entries) {
        if (!current()) return false;
        final entry = _entries[pair.key]!;
        if (!await _check(
          entry,
          pair.value,
          preview: false,
          current: current,
        )) {
          if (current()) {
            error = entry.error ?? 'Finish editing before submitting.';
            entry.field.focusNode?.requestFocus();
            final context = entry.field.focusNode?.context;
            if (context != null && context.mounted) {
              unawaited(Scrollable.ensureVisible(context));
            }
          }
          return false;
        }
      }
      if (!current() || service._closed) return false;
      await onReady(values);
      return true;
    } finally {
      _submitting = false;
      _notify();
    }
  }

  void _dispose() {
    _disposed = true;
    for (final e in _entries.values) {
      e.dispose();
    }
    for (final c in _owned.values) {
      c.dispose();
    }
    _entries.clear();
  }
}

extension GuardInput on Widget {
  /// Decorate an existing controller-backed field inside GuardForm.
  /// Custom widgets supply the controller explicitly.
  Widget guarded({
    String? name,
    TextEditingController? controller,
    String? profile,
    List<GuardPack> add = const [],
    GuardTrigger? trigger,
    Duration? debounce,
    String? message,
    FocusNode? focusNode,
    bool exempt = false,
  }) {
    final input = this;
    final value =
        controller ??
        switch (input) {
          TextField() => input.controller,
          TextFormField() => input.controller,
          _ => null,
        };
    if ((input is TextField && input.controller != value) ||
        (input is TextFormField && input.controller != value)) {
      throw FlutterError('Use the controller attached to the decorated field.');
    }
    if (value == null) {
      throw FlutterError('Supply a controller or use GuardedTextFormField.');
    }
    return _GuardBinding(
      name: name,
      field: GuardField(
        value,
        profile: profile,
        add: add,
        trigger: trigger,
        debounce: debounce,
        message: message,
        focusNode: focusNode,
        exempt: exempt,
      ),
      child: this,
    );
  }
}

class _GuardBinding extends StatefulWidget {
  const _GuardBinding({
    required this.name,
    required this.field,
    required this.child,
  });
  final String? name;
  final GuardField field;
  final Widget child;
  @override
  State<_GuardBinding> createState() => _GuardBindingState();
}

class _GuardBindingState extends State<_GuardBinding> {
  GuardFormController? _form;
  late final String _autoName = 'input-${identityHashCode(this)}';
  String get _name => widget.name ?? _autoName;
  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final form = context
        .dependOnInheritedWidgetOfExactType<_FormProvider>()
        ?.form;
    if (form == null) throw FlutterError('A guarded field requires GuardForm.');
    if (form != _form) _form?._remove(_name, this);
    _form = form;
    form._bind(_name, widget.field, this);
  }

  @override
  void didUpdateWidget(_GuardBinding oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.name != oldWidget.name) {
      _form?._remove(oldWidget.name ?? _autoName, this);
    }
    _form?._bind(_name, widget.field, this);
  }

  @override
  void dispose() {
    _form?._remove(_name, this);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final form = _form!;
    final error = form.errorFor(_name);
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onFocusChange: (focused) {
        if (!focused && widget.field.focusNode == null) {
          form._entries[_name]?.blur();
        }
      },
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          widget.child,
          if (error != null)
            Semantics(
              liveRegion: true,
              child: Text(
                error,
                style: TextStyle(color: Theme.of(context).colorScheme.error),
              ),
            ),
        ],
      ),
    );
  }
}

/// A managed Flutter input. For a custom design system use .guarded().
class GuardedTextFormField extends StatefulWidget {
  const GuardedTextFormField({
    super.key,
    required this.name,
    this.profile,
    this.trigger,
    this.debounce,
    this.exempt = false,
    this.add = const [],
    this.decoration = const InputDecoration(),
    this.validator,
    this.maxLines = 1,
    this.initialValue,
    this.onChanged,
    this.message,
  });
  final String name;
  final String? profile;
  final GuardTrigger? trigger;
  final List<GuardPack> add;
  final Duration? debounce;
  final bool exempt;
  final InputDecoration decoration;
  final FormFieldValidator<String>? validator;
  final int? maxLines;
  final String? initialValue;
  final ValueChanged<String>? onChanged;
  final String? message;
  @override
  State<GuardedTextFormField> createState() => _GuardedTextFormFieldState();
}

class _GuardedTextFormFieldState extends State<GuardedTextFormField> {
  late final _controller = TextEditingController(text: widget.initialValue);
  final _focus = FocusNode();
  @override
  void dispose() {
    _controller.dispose();
    _focus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) =>
      TextFormField(
        controller: _controller,
        focusNode: _focus,
        decoration: widget.decoration,
        validator: widget.validator,
        maxLines: widget.maxLines,
        onChanged: widget.onChanged,
      ).guarded(
        name: widget.name,
        profile: widget.profile,
        trigger: widget.trigger,
        debounce: widget.debounce,
        exempt: widget.exempt,
        add: widget.add,
        focusNode: _focus,
        message: widget.message,
      );
}

/// Optional content-free feedback for an app-owned review screen.
/// Only show a report for the current edit. Always check again at submission.
class GuardReview extends StatelessWidget {
  const GuardReview({
    super.key,
    required this.report,
    this.onEdit,
    this.onRetry,
  });
  final GuardReport report;
  final VoidCallback? onEdit;
  final VoidCallback? onRetry;

  @override
  Widget build(BuildContext context) {
    final incomplete =
        report.status != GuardStatus.complete || report.warnings.isNotEmpty;
    final callback = incomplete ? onRetry : onEdit;
    return Semantics(
      liveRegion: true,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            report.canSubmit
                ? 'No matches in the selected checks.'
                : incomplete
                ? 'Check incomplete. Please try again.'
                : 'Review sensitive information before continuing.',
          ),
          if (!report.canSubmit && callback != null)
            TextButton(
              onPressed: callback,
              child: Text(incomplete ? 'Retry' : 'Edit'),
            ),
        ],
      ),
    );
  }
}
