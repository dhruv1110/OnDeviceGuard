part of '../ondevice_guard.dart';

/// Formats a multi-field error summary for form banners and screen readers.
typedef GuardSummaryBuilder = String Function(int count, String firstError);

/// Localizable, content-free user-facing copy for [GuardForm] and [GuardReview].
final class GuardMessages {
  /// Configures user-visible labels and validation messages.
  const GuardMessages({
    this.matchError = 'Remove sensitive information and try again.',
    this.incompleteError = 'Check incomplete. Please retry.',
    this.inputTooLargeError = _defaultInputTooLargeError,
    this.initFailureError = 'Security check is unavailable on this device.',
    this.failureError = 'Unable to check this field. Please retry.',
    this.missingFieldsError = 'Some required fields are unavailable.',
    this.prepareError = _defaultPrepareError,
    this.editingError = 'Finish editing before submitting.',
    this.reviewClean = 'No matches in the selected checks.',
    this.reviewIncomplete = 'Check incomplete. Please try again.',
    this.reviewMatch = 'Review sensitive information before continuing.',
    this.retryLabel = 'Retry',
    this.editLabel = 'Edit',
    this.redactLabel = 'Redact',
    this.categoryLabels = defaultCategoryLabels,
    this.detectorLabels = const {},
    this.matchMessageBuilder,
    this.multipleFieldsSummaryBuilder,
  });

  static const String _defaultInputTooLargeError =
      'Text is too long to check. Shorten it and try again.';
  static const String _defaultPrepareError =
      'Cannot prepare the form. Check the input size and try again.';

  /// Human-readable default labels for fixed SDK categories (zero matched text, zero caller rule IDs).
  static const Map<String, String> defaultCategoryLabels = {
    'piiFinancial': 'payment or bank details',
    'piiIdentity': 'government ID',
    'piiContact': 'contact details',
    'secretCredential': 'password or access key',
    'credentialIdentifier': 'access key identifier',
    'custom': 'restricted information',
  };

  /// Default message for a detected match.
  final String matchError;

  /// Shown when required checks could not finish.
  final String incompleteError;

  /// Shown for input exceeding the configured size budget.
  final String inputTooLargeError;

  /// Shown when the local service cannot start.
  final String initFailureError;

  /// Fallback message when a check fails.
  final String failureError;

  /// Shown when required form registrations are missing.
  final String missingFieldsError;

  /// Shown when the submission cannot be prepared.
  final String prepareError;

  /// Shown when a field changes during submission.
  final String editingError;

  /// Review message for a clean result.
  final String reviewClean;

  /// Review message when coverage is insufficient.
  final String reviewIncomplete;

  /// Review message when a rule matched.
  final String reviewMatch;

  /// Action label for repeating an unsuccessful check.
  final String retryLabel;

  /// Action label for returning to the input.
  final String editLabel;

  /// Action label for replacing matched text.
  final String redactLabel;

  /// Labels keyed by finding category.
  final Map<String, String> categoryLabels;

  /// Display names keyed by versioned detector ID.
  final Map<String, String> detectorLabels;

  /// Optional formatter for a held result. Avoid exposing sensitive text.
  final String Function(GuardReport report)? matchMessageBuilder;

  /// Formats a summary of errors across several fields.
  final GuardSummaryBuilder? multipleFieldsSummaryBuilder;

  /// Formats a human-friendly match message using fixed SDK categories (never raw text or caller rule IDs).
  String formatMatch(GuardReport report, {String? fieldOverride}) {
    if (fieldOverride != null) return fieldOverride;
    if (matchMessageBuilder != null) return matchMessageBuilder!(report);
    final labels = <String>{};
    for (final finding in report.findings) {
      final label =
          detectorLabels[finding.detector] ?? categoryLabels[finding.category];
      if (label != null && label.isNotEmpty) labels.add(label);
    }
    if (labels.isEmpty) return matchError;
    final list = labels.toList();
    final joined = list.length == 1
        ? list.first
        : '${list.sublist(0, list.length - 1).join(', ')} or ${list.last}';
    return 'Remove $joined and try again.';
  }

  /// Formats a concise multi-field summary for form banners and screen readers.
  String formatMultipleSummary(int count, String firstError) {
    if (multipleFieldsSummaryBuilder != null) {
      return multipleFieldsSummaryBuilder!(count, firstError);
    }
    if (count <= 1) return firstError;
    return '$count fields need attention. $firstError';
  }

  /// Formats a user-facing message for an exception, distinguishing permanent size/init errors from retries.
  String formatException(GuardException error) => switch (error.code) {
    GuardErrorCode.inputTooLarge => inputTooLargeError,
    GuardErrorCode.unsupportedCapability => initFailureError,
    _ => failureError,
  };
}

/// One coordinator for all forms below this widget.
/// Value equality on [GuardConfig] and cloned [GuardLimits] prevents engine
/// recreation during normal widget rebuilds.
class GuardScope extends StatefulWidget {
  /// Creates and owns a local guard service for descendant widgets.
  const GuardScope({
    super.key,
    required this.config,
    this.limits,
    this.showDeveloperNotice = true,
    this.messages,
    this.messagesBuilder,
    this.onEvaluation,
    this.onInitError,
    required this.child,
  }) : _testingService = null;

  const GuardScope._(
    this._testingService, {
    super.key,
    required this.config,
    required this.limits,
    required this.showDeveloperNotice,
    required this.messages,
    required this.messagesBuilder,
    required this.onEvaluation,
    required this.onInitError,
    required this.child,
  });

  /// Injects a test [GuardService] (from `package:ondevice_guard/testing.dart`).
  /// Derives [config] directly from [service] so policies cannot diverge.
  /// Hard-blocked in release builds ([kReleaseMode]).
  @visibleForTesting
  factory GuardScope.forTesting({
    Key? key,
    required GuardService service,
    GuardMessages? messages,
    GuardMessages Function(BuildContext)? messagesBuilder,
    void Function(GuardEvaluationMetrics)? onEvaluation,
    required Widget child,
  }) {
    if (kReleaseMode) {
      throw UnsupportedError(
        'GuardScope.forTesting cannot be used in release.',
      );
    }
    return GuardScope._(
      service,
      key: key,
      config: service.config,
      limits: null,
      showDeveloperNotice: false,
      messages: messages,
      messagesBuilder: messagesBuilder,
      onEvaluation: onEvaluation,
      onInitError: null,
      child: child,
    );
  }

  /// Default checks, profiles and trigger settings for this service.
  final GuardConfig config;

  /// Optional resource budgets for the native engine.
  final GuardLimits? limits;

  /// Enables the one-time developer notice in debug builds.
  final bool showDeveloperNotice;

  /// Local labels and error messages for this subtree.
  final GuardMessages? messages;

  /// Resolves localized guard messages from the current context.
  final GuardMessages Function(BuildContext)? messagesBuilder;

  /// Local metrics callback. May include previews and must not transmit events.
  final void Function(GuardEvaluationMetrics)? onEvaluation;

  /// Receives a sanitized error if service creation fails.
  final void Function(GuardException)? onInitError;

  /// Subtree that inherits the guard service.
  final Widget child;
  final GuardService? _testingService;

  /// Obtains the nearest guard service, awaiting initialization if necessary.
  static Future<GuardService> of(BuildContext context) {
    final scope = context.dependOnInheritedWidgetOfExactType<_GuardProvider>();
    if (scope == null) throw FlutterError('GuardScope is required.');
    return scope.service;
  }

  /// Looks up localized messages for a descendant.
  static GuardMessages messagesOf(BuildContext context) {
    final scope = context.dependOnInheritedWidgetOfExactType<_GuardProvider>();
    if (scope == null) return const GuardMessages();
    final built = scope.messagesBuilder?.call(context);
    return built ?? scope.messages ?? const GuardMessages();
  }

  @override
  State<GuardScope> createState() => _GuardScopeState();
}

class _GuardScopeState extends State<GuardScope> {
  late Future<GuardService> _service;
  GuardLimits? _capturedLimits;

  Future<GuardService> _open(
    GuardConfig config,
    GuardLimits? limits,
    bool showDeveloperNotice, [
    Future<GuardService>? previous,
  ]) async {
    if (previous != null) await _disposeService(previous);
    try {
      return await GuardService.create(
        config: config,
        limits: limits,
        showDeveloperNotice: showDeveloperNotice,
        onEvaluation: widget.onEvaluation,
      );
    } catch (error) {
      final mapped = _mapGuardError(error);
      widget.onInitError?.call(mapped);
      throw mapped;
    }
  }

  void _replace([Future<GuardService>? previous]) {
    final testing = widget._testingService;
    if (testing != null) {
      testing.setOnEvaluation(widget.onEvaluation);
      _service = Future<GuardService>.value(testing);
      return;
    }
    _capturedLimits = _cloneLimits(widget.limits);
    _service = _open(
      widget.config,
      _capturedLimits,
      widget.showDeveloperNotice,
      previous,
    );
    // Creation failure stays observable by every reader of the original future.
    _service.ignore();
  }

  Future<void> _disposeService(Future<GuardService> service) async {
    if (widget._testingService != null) return;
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
    final nextLimits = _cloneLimits(widget.limits);
    final testingChanged = !identical(
      oldWidget._testingService,
      widget._testingService,
    );
    final engineInputsChanged =
        testingChanged ||
        oldWidget.config != widget.config ||
        _capturedLimits != nextLimits ||
        oldWidget.showDeveloperNotice != widget.showDeveloperNotice;
    if (engineInputsChanged) {
      _replace(oldWidget._testingService == null ? _service : null);
    } else if (oldWidget.onEvaluation != widget.onEvaluation) {
      // Update callback live without recreating the native engine.
      final onEvaluation = widget.onEvaluation;
      final update = _service.then(
        (svc) => svc.setOnEvaluation(onEvaluation),
        onError: (_) {},
      );
      unawaited(update);
    }
  }

  @override
  void dispose() {
    if (widget._testingService == null) {
      unawaited(_disposeService(_service));
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => _GuardProvider(
    service: _service,
    config: widget.config,
    messages: widget.messages,
    messagesBuilder: widget.messagesBuilder,
    child: widget.child,
  );
}

class _GuardProvider extends InheritedWidget {
  const _GuardProvider({
    required this.service,
    required this.config,
    required this.messages,
    required this.messagesBuilder,
    required super.child,
  });
  final Future<GuardService> service;
  final GuardConfig config;
  final GuardMessages? messages;
  final GuardMessages Function(BuildContext)? messagesBuilder;
  @override
  bool updateShouldNotify(_GuardProvider oldWidget) =>
      service != oldWidget.service ||
      messages != oldWidget.messages ||
      messagesBuilder != oldWidget.messagesBuilder;
}

/// Bind an externally owned input. Exemption still enforces mandatory packs.
final class GuardField {
  /// Registers an existing controller with optional field-specific policy overrides.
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

  /// Controller holding the current field text.
  final TextEditingController controller;

  /// Name of a configured policy profile, or null to inherit the default.
  final String? profile;

  /// Additional packs checked alongside the selected profile.
  final List<GuardPack> add;

  /// When to request validation or a preview for this field or scope.
  final GuardTrigger? trigger;

  /// Quiet interval before a live preview starts after editing.
  final Duration? debounce;

  /// Field-specific validation message for a held check.
  final String? message;

  /// Focus source used to detect blur events.
  final FocusNode? focusNode;

  /// Explicitly excludes this field from guard checks. Handle sensitive data separately.
  final bool exempt;
}

/// Registers fields for coordinated validation and guarded submission.
class GuardForm extends StatefulWidget {
  /// Creates a form with registered inputs and an optional expected field set.
  const GuardForm({
    super.key,
    this.defaultProfile,
    this.trigger,
    this.fields = const {},
    this.expectedFields,
    this.formKey,
    this.messages,
    this.onError,
    this.showFormError = true,
    this.formErrorBuilder,
    required this.builder,
  });

  /// Fallback profile for registered fields without an override.
  final String? defaultProfile;

  /// When to request validation or a preview for this field or scope.
  final GuardTrigger? trigger;

  /// Named fields managed by the application outside guarded widgets.
  final Map<String, GuardField> fields;

  /// Expected registration names. A mismatch holds the submission.
  final Set<String>? expectedFields;

  /// Optional key for the underlying Flutter form.
  final GlobalKey<FormState>? formKey;

  /// Local labels and error messages for this subtree.
  final GuardMessages? messages;

  /// Optional content-free error hook. `fieldName` is private app metadata — do not log it.
  final void Function(String? fieldName, GuardException error)? onError;

  /// Whether to show the aggregate validation message.
  final bool showFormError;

  /// Builds the form-level validation error widget.
  final Widget Function(BuildContext context, String error)? formErrorBuilder;

  /// Builds the form content with access to the guard controller.
  final Widget Function(BuildContext context, GuardFormController form) builder;
  @override
  State<GuardForm> createState() => _GuardFormState();
}

class _FormProvider extends InheritedWidget {
  const _FormProvider({required this.form, required super.child});
  final GuardFormController form;
  @override
  bool updateShouldNotify(_FormProvider oldWidget) => form != oldWidget.form;
}

class _GuardFormState extends State<GuardForm> {
  final _key = GlobalKey<FormState>();
  late final GuardFormController form = GuardFormController._(this);
  late _GuardProvider scope;
  Future<GuardService>? _lastService;

  GuardMessages get _messages =>
      widget.messages ??
      scope.messagesBuilder?.call(context) ??
      scope.messages ??
      const GuardMessages();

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
    if (!identical(_lastService, provider.service)) {
      _lastService = provider.service;
      form._reset();
    }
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
  Widget build(BuildContext context) {
    final formChild = Form(
      key: widget.formKey ?? _key,
      child: Builder(
        builder: (context) {
          final body = widget.builder(context, form);
          if (!widget.showFormError) return body;
          Widget? errorWidget;
          final formError = form.error;
          if (formError != null) {
            errorWidget = widget.formErrorBuilder?.call(context, formError);
            errorWidget ??= Padding(
              padding: const EdgeInsetsDirectional.only(top: 8),
              child: Text(
                formError,
                style: TextStyle(color: Theme.of(context).colorScheme.error),
              ),
            );
          }
          return Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Flexible(fit: FlexFit.loose, child: body),
              ?errorWidget,
            ],
          );
        },
      ),
    );
    return _FormProvider(form: form, child: formChild);
  }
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
  BuildContext? bindingContext;
  TextEditingValue _value;
  int revision = 0;
  Timer? timer;
  GuardCheck? active;
  bool checking = false;
  String? error;
  GuardReport? report;
  GuardException? errorDetails;

  GuardTrigger get trigger =>
      field.trigger ??
      form._state.widget.trigger ??
      form._state.scope.config.trigger;

  void _ping() {
    if (!form._disposed) form._fieldNotifier(name).value++;
  }

  void _syncHighlights() {
    final ctrl = field.controller;
    if (ctrl is GuardedTextEditingController) {
      ctrl.setFindings(report?.findings ?? const []);
    }
  }

  void cancel() {
    revision++;
    timer?.cancel();
    checking = false;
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
    final hadFieldState =
        error != null || report != null || errorDetails != null;
    if (hadFieldState) {
      error = null;
      report = null;
      errorDetails = null;
      _syncHighlights();
      _ping();
    }
    if (form.error != null) {
      form.error = null;
      form._notify();
    }
    if (trigger == GuardTrigger.live && next.composing.isCollapsed) {
      var allowLive = true;
      if (!field.exempt) {
        try {
          final resolvedPlan = form._state.scope.config._resolve(
            field.profile ?? form._state.widget.defaultProfile,
            field.add,
          );
          allowLive = !resolvedPlan.hasSemanticEscalation;
        } catch (_) {
          // Defer policy resolution errors to explicit check().
        }
      }
      if (allowLive) {
        timer = Timer(
          field.debounce ?? form._state.scope.config.debounce,
          () => unawaited(form.check(name)),
        );
      }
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
  final _notifiers = <String, ValueNotifier<int>>{};
  final _owned = <String, TextEditingController>{};
  final _externalOwner = Object();

  ValueNotifier<int> _fieldNotifier(String name) =>
      _notifiers.putIfAbsent(name, () => ValueNotifier<int>(0));
  int _generation = 0;
  bool _disposed = false;
  bool _submitting = false;
  bool _invalidDeclaration = false;

  /// Whether a coordinated submission is in progress.
  bool get submitting => _submitting;

  /// Current form-level validation message, if any.
  String? error;

  /// Current user-facing error for [name], if any.
  String? errorFor(String name) => _entries[name]?.error;

  /// Alias of [errorFor] for wiring into `InputDecoration.errorText` when `showInlineError: false`.
  String? decorationErrorFor(String name) => _entries[name]?.error;

  /// Latest local [GuardReport] for [name] on the unmodified text, if any.
  /// Treat reports as private; never log raw reports.
  GuardReport? reportFor(String name) => _entries[name]?.report;

  /// Latest content-free [GuardException] for [name], if a check threw.
  GuardException? errorDetailsFor(String name) => _entries[name]?.errorDetails;

  /// Whether [name] currently has an evaluation in flight.
  bool isChecking(String name) => _entries[name]?.checking ?? false;

  void _notify() {
    if (!_disposed && _state.mounted) _state.setStateSafely();
  }

  void _reset() {
    _generation++;
    for (final e in _entries.values) {
      e.cancel();
      e.error = null;
      e.report = null;
      e.errorDetails = null;
      e._syncHighlights();
      e._ping();
    }
    error = null;
  }

  /// Obtains a managed editing controller for a named form field.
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

  void _bind(
    String name,
    GuardField field,
    Object owner, {
    BuildContext? bindingContext,
  }) {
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
        previous.bindingContext = bindingContext ?? previous.bindingContext;
        return;
      }
      previous.dispose();
    }
    _generation++;
    final entry = _Entry(field, owner, name, this);
    entry.bindingContext = bindingContext;
    _entries[name] = entry;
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
    e.checking = true;
    e._ping();
    final messages = _state._messages;
    try {
      final service = await _state.scope.service;
      if (!current()) return false;
      if (field.exempt && service.config.mandatoryPacks.isEmpty) {
        e.report = null;
        e.error = null;
        e.errorDetails = null;
        e._syncHighlights();
        return true;
      }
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
      e.report = report;
      e.errorDetails = null;
      e.error = report.canSubmit
          ? null
          : report.status == GuardStatus.complete
          ? messages.formatMatch(report, fieldOverride: field.message)
          : messages.incompleteError;
      e._syncHighlights();
      return report.canSubmit;
    } catch (caught) {
      final mapped = _mapGuardError(caught);
      if (current()) {
        e.report = null;
        e.errorDetails = mapped;
        e.error = messages.formatException(mapped);
        e._syncHighlights();
        _state.widget.onError?.call(e.name, mapped);
      }
      return false;
    } finally {
      e.checking = false;
      e._ping();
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
    return ok;
  }

  /// Replaces the text in [name] with the Rust-produced redacted copy strictly
  /// when `status == GuardStatus.complete && action == GuardAction.redact`.
  /// Returns `true` only when redaction succeeded and updated the field.
  Future<bool> redactField(String name) async {
    final e = _entries[name];
    if (_disposed || _submitting || e == null) return false;
    final field = e.field;
    if (!field.controller.value.composing.isCollapsed) return false;
    final snapshotText = field.controller.text;
    final revision = e.revision;
    try {
      final service = await _state.scope.service;
      if (_disposed || _submitting || revision != e.revision) return false;
      if (field.exempt && service.config.mandatoryPacks.isEmpty) return false;
      final plan = service._resolve(
        field.exempt ? null : field.profile ?? _state.widget.defaultProfile,
        field.add,
        field.exempt,
      );
      final result = await service._redactPlan(snapshotText, plan);
      if (_disposed ||
          _submitting ||
          revision != e.revision ||
          field.controller.text != snapshotText) {
        return false;
      }
      final redacted = result.redactedText;
      if (redacted == null) return false;
      field.controller.value = TextEditingValue(
        text: redacted,
        selection: TextSelection.collapsed(offset: redacted.length),
      );
      return true;
    } catch (caught) {
      final mapped = _mapGuardError(caught);
      if (!_disposed) {
        e.errorDetails = mapped;
        e.error = _state._messages.formatException(mapped);
        e._ping();
        _state.widget.onError?.call(name, mapped);
      }
      return false;
    }
  }

  void _announceError(String summary) {
    if (_disposed || !_state.mounted) return;
    final view = View.maybeOf(_state.context);
    if (view == null) return;
    final direction =
        Directionality.maybeOf(_state.context) ?? TextDirection.ltr;
    unawaited(SemanticsService.sendAnnouncement(view, summary, direction));
  }

  void _focusAndScroll(_Entry entry) {
    entry.field.focusNode?.requestFocus();
    final targetContext =
        entry.field.focusNode?.context ?? entry.bindingContext;
    if (targetContext != null && targetContext.mounted) {
      unawaited(Scrollable.ensureVisible(targetContext));
    }
  }

  static bool _isConfirmableWarn(_Entry entry) {
    final report = entry.report;
    if (report == null || entry.errorDetails != null) return false;
    if (report.status != GuardStatus.complete) return false;
    if (report.action != GuardAction.warn) return false;
    if (report.coverage.isEmpty) return false;
    return report.coverage.every(
      (c) => !c.required || c.state == GuardCoverageState.completed,
    );
  }

  /// Evaluates every registered field and invokes [onReady] only when all
  /// checks succeed.
  ///
  /// When [onWarnConfirm] is supplied and **every** field has complete required
  /// coverage with at least one `GuardAction.warn` and zero `redact`/`block`/
  /// `needsReview` decisions, [onWarnConfirm] may authorize submission after
  /// explicit user confirmation. Any edit, disposal, close, or exception during
  /// [onWarnConfirm] fails closed (`false`).
  Future<bool> submit({
    required FutureOr<void> Function(Map<String, String>) onReady,
    Future<bool> Function(Map<String, GuardReport> warnings)? onWarnConfirm,
  }) async {
    if (_submitting || _disposed) return false;
    _submitting = true;
    _reset();
    _notify();
    final messages = _state._messages;
    try {
      // Commit active IME composition (e.g., Gboard underlined last word or CJK IME)
      // before capturing snapshots so clean inputs are not rejected mid-composition.
      var hasComposing = false;
      for (final e in _entries.values) {
        if (!e.field.controller.value.composing.isCollapsed) {
          hasComposing = true;
          break;
        }
      }
      if (hasComposing) {
        FocusManager.instance.primaryFocus?.unfocus();
        await Future<void>.delayed(Duration.zero);
        if (_disposed) return false;
      }

      final formState = (_state.widget.formKey ?? _state._key).currentState;
      final formValid = formState?.validate() == true;
      final expected = _state.widget.expectedFields;
      if (_invalidDeclaration ||
          _entries.isEmpty ||
          (expected != null && !setEquals(expected, _entries.keys.toSet()))) {
        error = messages.missingFieldsError;
        _announceError(error!);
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
      } catch (caught) {
        final mapped = _mapGuardError(caught);
        _state.widget.onError?.call(null, mapped);
        error = mapped.code == GuardErrorCode.unsupportedCapability
            ? messages.initFailureError
            : mapped.code == GuardErrorCode.inputTooLarge
            ? messages.inputTooLargeError
            : messages.prepareError;
        _announceError(error!);
        return false;
      }

      final failing = <_Entry>[];
      final warnReports = <String, GuardReport>{};
      var hasNonWarnFailure = false;

      for (final pair in values.entries) {
        if (!current()) return false;
        final entry = _entries[pair.key]!;
        final ok = await _check(
          entry,
          pair.value,
          preview: false,
          current: current,
        );
        if (!current()) return false;
        if (!ok) {
          failing.add(entry);
          if (_isConfirmableWarn(entry)) {
            warnReports[pair.key] = entry.report!;
          } else {
            hasNonWarnFailure = true;
          }
        }
      }

      if (!current() || service._closed) return false;
      if (!formValid) {
        if (failing.isNotEmpty) {
          final firstError = failing.first.error ?? messages.editingError;
          error = messages.formatMultipleSummary(failing.length, firstError);
          _announceError(error!);
        }
        return false;
      }

      if (failing.isNotEmpty) {
        if (!hasNonWarnFailure &&
            warnReports.isNotEmpty &&
            onWarnConfirm != null) {
          var confirmed = false;
          try {
            confirmed = await onWarnConfirm(
              Map<String, GuardReport>.unmodifiable(warnReports),
            );
          } catch (_) {
            confirmed = false;
          }
          // Re-verify immutable generation & service open state after async dialog.
          if (!confirmed || !current() || service._closed) {
            if (current()) {
              final firstError = failing.first.error ?? messages.editingError;
              final count = failing.length;
              error = messages.formatMultipleSummary(count, firstError);
              _announceError(error!);
              _focusAndScroll(failing.first);
            }
            return false;
          }
          await onReady(values);
          return true;
        }
        final firstError = failing.first.error ?? messages.editingError;
        error = messages.formatMultipleSummary(failing.length, firstError);
        _announceError(error!);
        _focusAndScroll(failing.first);
        return false;
      }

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
    for (final n in _notifiers.values) {
      n.dispose();
    }
    for (final c in _owned.values) {
      c.dispose();
    }
    _entries.clear();
    _notifiers.clear();
  }
}

/// Connects an existing Flutter input widget to a guarded form.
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
    bool showInlineError = true,
    Widget Function(BuildContext, String, GuardReport?)? errorBuilder,
  }) {
    final input = this;
    final value =
        controller ??
        switch (input) {
          TextField() => input.controller,
          TextFormField() => input.controller,
          _ => null,
        };
    final resolvedFocus =
        focusNode ?? (input is TextField ? input.focusNode : null);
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
        focusNode: resolvedFocus,
        exempt: exempt,
      ),
      showInlineError: showInlineError,
      errorBuilder: errorBuilder,
      child: this,
    );
  }
}

class _GuardBinding extends StatefulWidget {
  const _GuardBinding({
    required this.name,
    required this.field,
    required this.showInlineError,
    required this.errorBuilder,
    required this.child,
  });
  final String? name;
  final GuardField field;
  final bool showInlineError;
  final Widget Function(BuildContext, String, GuardReport?)? errorBuilder;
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
    form._bind(_name, widget.field, this, bindingContext: context);
  }

  @override
  void didUpdateWidget(_GuardBinding oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.name != oldWidget.name) {
      _form?._remove(oldWidget.name ?? _autoName, this);
    }
    _form?._bind(_name, widget.field, this, bindingContext: context);
  }

  @override
  void dispose() {
    _form?._remove(_name, this);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final form = _form!;
    final listenable = form._fieldNotifier(_name);
    final Widget content;
    if (!widget.showInlineError) {
      content = widget.child;
    } else {
      content = ValueListenableBuilder<int>(
        valueListenable: listenable,
        builder: (context, _, child) {
          final error = form.errorFor(_name);
          if (error == null) return child!;
          final report = form.reportFor(_name);
          var inline = widget.errorBuilder?.call(context, error, report);
          inline ??= Padding(
            padding: const EdgeInsetsDirectional.only(top: 6, start: 12),
            child: Text(
              error,
              style: TextStyle(color: Theme.of(context).colorScheme.error),
            ),
          );
          return Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [child!, inline],
          );
        },
        child: widget.child,
      );
    }
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onFocusChange: (focused) {
        if (!focused && widget.field.focusNode == null) {
          form._entries[_name]?.blur();
        }
      },
      child: content,
    );
  }
}

/// A managed Flutter input with built-in Material error association
/// (`InputDecoration.errorText`) and optional UTF-16 span highlighting.
/// For a custom design system use `.guarded()`.
class GuardedTextFormField extends StatefulWidget {
  /// Registers a named Flutter text input with the nearest guard form.
  const GuardedTextFormField({
    super.key,
    required this.name,
    this.controller,
    this.focusNode,
    this.profile,
    this.trigger,
    this.debounce,
    this.exempt = false,
    this.add = const [],
    this.decoration = const InputDecoration(),
    this.validator,
    this.maxLines = 1,
    this.minLines,
    this.maxLength,
    this.initialValue,
    this.onChanged,
    this.onFieldSubmitted,
    this.keyboardType,
    this.textInputAction,
    this.autofillHints,
    this.enabled,
    this.readOnly = false,
    this.obscureText = false,
    this.style,
    this.inputFormatters,
    this.autovalidateMode,
    this.highlightFindings = true,
    this.message,
  });

  /// Unique field key used for registration and captured submission.
  final String name;

  /// Controller holding the current field text.
  final TextEditingController? controller;

  /// Focus source used to detect blur events.
  final FocusNode? focusNode;

  /// Name of a configured policy profile, or null to inherit the default.
  final String? profile;

  /// When to request validation or a preview for this field or scope.
  final GuardTrigger? trigger;

  /// Additional packs checked alongside the selected profile.
  final List<GuardPack> add;

  /// Quiet interval before a live preview starts after editing.
  final Duration? debounce;

  /// Explicitly excludes this field from guard checks. Handle sensitive data separately.
  final bool exempt;

  /// Visual decoration applied to the text input.
  final InputDecoration decoration;

  /// Additional application validation run by Flutter.
  final FormFieldValidator<String>? validator;

  /// Maximum visible text lines before scrolling.
  final int? maxLines;

  /// Minimum visible text lines.
  final int? minLines;

  /// Maximum editable character count.
  final int? maxLength;

  /// Starting input when no external controller supplies text.
  final String? initialValue;

  /// Called after a user edit.
  final ValueChanged<String>? onChanged;

  /// Called when the keyboard submits the field.
  final ValueChanged<String>? onFieldSubmitted;

  /// Requested keyboard layout.
  final TextInputType? keyboardType;

  /// Action presented by the software keyboard.
  final TextInputAction? textInputAction;

  /// Platform suggestions used to autofill this field.
  final Iterable<String>? autofillHints;

  /// Whether this input accepts interaction.
  final bool? enabled;

  /// Whether editing is disabled while the value remains selectable.
  final bool readOnly;

  /// Whether to mask the displayed value. The engine still receives the text.
  final bool obscureText;

  /// Text appearance for the editable value.
  final TextStyle? style;

  /// Edit transforms applied before text validation.
  final List<TextInputFormatter>? inputFormatters;

  /// When Flutter should run the field validator.
  final AutovalidateMode? autovalidateMode;

  /// Whether to highlight confirmed matches in the editing controller.
  final bool highlightFindings;

  /// Field-specific validation message for a held check.
  final String? message;

  @override
  State<GuardedTextFormField> createState() => _GuardedTextFormFieldState();
}

class _GuardedTextFormFieldState extends State<GuardedTextFormField> {
  TextEditingController? _ownedController;
  FocusNode? _ownedFocus;

  TextEditingController get _controller {
    final external = widget.controller;
    if (external != null) return external;
    final existing = _ownedController;
    if (existing != null) return existing;
    final created = widget.highlightFindings
        ? GuardedTextEditingController(text: widget.initialValue)
        : TextEditingController(text: widget.initialValue);
    _ownedController = created;
    return created;
  }

  FocusNode get _focus => widget.focusNode ?? (_ownedFocus ??= FocusNode());

  @override
  void dispose() {
    _ownedController?.dispose();
    _ownedFocus?.dispose();
    super.dispose();
  }

  Widget _buildField(String? guardError) => TextFormField(
    controller: _controller,
    focusNode: _focus,
    decoration: widget.decoration.errorText != null
        ? widget.decoration
        : widget.decoration.copyWith(errorText: guardError),
    validator: widget.validator,
    maxLines: widget.obscureText ? 1 : widget.maxLines,
    minLines: widget.minLines,
    maxLength: widget.maxLength,
    onChanged: widget.onChanged,
    onFieldSubmitted: widget.onFieldSubmitted,
    keyboardType: widget.keyboardType,
    textInputAction: widget.textInputAction,
    autofillHints: widget.autofillHints,
    enabled: widget.enabled,
    readOnly: widget.readOnly,
    obscureText: widget.obscureText,
    style: widget.style,
    inputFormatters: widget.inputFormatters,
    autovalidateMode: widget.autovalidateMode,
  );

  @override
  Widget build(BuildContext context) {
    final form = context
        .dependOnInheritedWidgetOfExactType<_FormProvider>()
        ?.form;
    final listenable = form?._fieldNotifier(widget.name);
    final Widget fieldWidget;
    if (listenable == null) {
      fieldWidget = _buildField(form?.errorFor(widget.name));
    } else {
      fieldWidget = ValueListenableBuilder<int>(
        valueListenable: listenable,
        builder: (context, _, _) => _buildField(form?.errorFor(widget.name)),
      );
    }

    // Inline error is already associated directly with InputDecoration.errorText
    // so Material error borders, RTL spacing, and VoiceOver/TalkBack work natively.
    return fieldWidget.guarded(
      name: widget.name,
      controller: _controller,
      profile: widget.profile,
      trigger: widget.trigger,
      debounce: widget.debounce,
      exempt: widget.exempt,
      add: widget.add,
      focusNode: _focus,
      message: widget.message,
      showInlineError: false,
    );
  }
}

/// Optional content-free feedback for an app-owned review screen.
/// Only show a report for the current edit. Always check again at submission.
class GuardReview extends StatelessWidget {
  /// Displays a decision with application-provided remediation callbacks.
  const GuardReview({
    super.key,
    required this.report,
    this.messages,
    this.onEdit,
    this.onRetry,
    this.onRedact,
  });

  /// Current result to explain to the user.
  final GuardReport report;

  /// Local labels and error messages for this subtree.
  final GuardMessages? messages;

  /// Returns to editing the held input.
  final VoidCallback? onEdit;

  /// Runs the check again after a failure.
  final VoidCallback? onRetry;

  /// Requests a transformed copy when available.
  final VoidCallback? onRedact;

  @override
  Widget build(BuildContext context) {
    final copy = messages ?? GuardScope.messagesOf(context);
    final incomplete =
        report.status != GuardStatus.complete || report.warnings.isNotEmpty;
    final canRedact =
        report.status == GuardStatus.complete &&
        report.action == GuardAction.redact &&
        onRedact != null;
    final callback = incomplete ? onRetry : onEdit;
    final statusText = report.canSubmit
        ? copy.reviewClean
        : incomplete
        ? copy.reviewIncomplete
        : copy.formatMatch(report);
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Semantics(liveRegion: true, child: Text(statusText)),
        if (!report.canSubmit && (callback != null || canRedact))
          Wrap(
            spacing: 8,
            children: [
              if (callback != null)
                TextButton(
                  onPressed: callback,
                  child: Text(incomplete ? copy.retryLabel : copy.editLabel),
                ),
              if (canRedact)
                TextButton(onPressed: onRedact, child: Text(copy.redactLabel)),
            ],
          ),
      ],
    );
  }
}
