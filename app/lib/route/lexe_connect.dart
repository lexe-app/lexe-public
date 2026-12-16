/// LexeConnect: approve or reject another app's request for wallet
/// credentials.
library;

import 'dart:async' show unawaited;
import 'dart:convert' show utf8;

import 'package:app_rs_dart/ffi/api.dart' show FiatRate, FiatRates;
import 'package:app_rs_dart/ffi/api.ext.dart' show FiatRatesExt;
import 'package:app_rs_dart/ffi/app.dart' show AppHandle;
import 'package:app_rs_dart/ffi/types.dart'
    show
        AuthMethod_LexeConnect,
        BestPaymentUriMethods,
        BitcoinOrFiat_Bitcoin,
        BitcoinOrFiat_Fiat,
        Budget,
        CredentialDecision,
        CredentialDecision_Approve,
        CredentialDecision_Reject,
        CredentialRequest,
        Network,
        RequesterDisplay,
        RequesterDisplay_Unverified,
        RequesterDisplay_Verified,
        Scope;
import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/material.dart';
import 'package:lexeapp/components.dart'
    show
        AccessItem,
        AccessKind,
        AnimatedFillButton,
        ErrorMessage,
        ErrorMessageSection,
        HeadingText,
        InfoCard,
        InfoRow,
        LxBackButton,
        LxCloseButton,
        LxCloseButtonKind,
        LxOutlinedButton,
        PhishingNotice,
        ScrollableSinglePageBody,
        SuccessCheckmarkModal,
        WarningCard,
        satsCode,
        showModalAsyncFlow;
import 'package:lexeapp/date_time_ext.dart';
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/route/clients.dart'
    show
        AccessCard,
        BudgetCard,
        BudgetEditorController,
        CredentialDetailRows,
        EditBudgetPage,
        ScopeExt,
        formatExpiration;
import 'package:lexeapp/route/scan.dart' show QrScanner;
import 'package:lexeapp/string_ext.dart';
import 'package:lexeapp/style.dart'
    show Fonts, LxColors, LxIcons, LxRadius, Space;
import 'package:lexeapp/url.dart' as url;

/// The user's delivered decision on a [CredentialRequest].
enum LexeConnectFlowResult { approved, rejected }

/// The LexeConnect approval screen. Pops with a [LexeConnectFlowResult] once
/// the response is delivered, or with null if the user backs out.
class LexeConnectPage extends StatefulWidget {
  const LexeConnectPage({
    super.key,
    required this.app,
    required this.fiatRate,
    required this.fiatRates,
    required this.request,
  });

  final AppHandle app;
  final ValueListenable<FiatRate?> fiatRate;
  final ValueListenable<FiatRates?> fiatRates;
  final CredentialRequest request;

  @override
  State<LexeConnectPage> createState() => _LexeConnectPageState();
}

class _LexeConnectPageState extends State<LexeConnectPage> {
  late final TextEditingController labelController = TextEditingController(
    text: this.widget.request.label ?? this.defaultLabel(),
  );

  late final BudgetEditorController budgetEditor =
      BudgetEditorController.fromBudget(this.widget.request.budget);

  /// The requested budget's currency, which the user can't change.
  late final String? fixedCurrency =
      switch (this.widget.request.budget?.limit) {
        null => null,
        BitcoinOrFiat_Bitcoin() => satsCode,
        BitcoinOrFiat_Fiat(:final currency) => currency,
      };

  /// The credential's expiration in ms since the UNIX epoch, or null to never
  /// expire. Prefilled from the request, else by [defaultExpiration].
  late final ValueNotifier<int?> expiresAtMs = ValueNotifier(
    this.widget.request.expiresAt ?? this.defaultExpiration(),
  );

  /// The decision being delivered, if any.
  final ValueNotifier<CredentialDecision?> pendingDecision = ValueNotifier(
    null,
  );
  final ValueNotifier<ErrorMessage?> errorMessage = ValueNotifier(null);

  late final List<AccessItem> accessItems = this.buildAccessItems();

  @override
  void dispose() {
    this.budgetEditor.dispose();
    this.errorMessage.dispose();
    this.expiresAtMs.dispose();
    this.labelController.dispose();
    this.pendingDecision.dispose();
    super.dispose();
  }

  /// A verified requester's name, else its domain, or null if unverified.
  String? requesterName() => switch (this.widget.request.requester) {
    RequesterDisplay_Verified(:final branding?) => branding.name,
    RequesterDisplay_Verified(:final domain) => domain,
    RequesterDisplay_Unverified() => null,
  };

  /// The label prefill when the request sets no label: the [requesterName],
  /// if it fits in a label.
  String? defaultLabel() {
    final label = this.requesterName();
    return (label != null && utf8.encode(label).length <= 64) ? label : null;
  }

  /// The expiration prefill when the request sets no expiration: never if it
  /// requests a budget, which caps what a leaked credential can spend, else one
  /// year out.
  int? defaultExpiration() => (this.widget.request.budget != null)
      ? null
      : DateTime.now().addMonths(12).millisecondsSinceEpoch;

  /// The budget to approve the request with, if it can spend.
  Budget? budget() =>
      this.widget.request.canSpend ? this.budgetEditor.budget() : null;

  /// Whether the budget's currency is bitcoin or a fiat with a rate in
  /// [fiatRates]. The budget editor's amount field needs that rate to start in
  /// the fiat.
  bool hasBudgetRate(FiatRates? fiatRates) {
    final currency =
        this.fixedCurrency ??
        switch (this.budgetEditor.limit.value) {
          BitcoinOrFiat_Fiat(:final currency) => currency,
          _ => satsCode,
        };
    return currency == satsCode || fiatRates?.findByFiat(currency) != null;
  }

  Future<void> onEditBudget() async {
    // While a decision is pending, the card ignores taps rather than going
    // read-only, which would remove the card's edit icon and shift the card.
    if (this.pendingDecision.value != null) return;

    await EditBudgetPage.show(
      context: this.context,
      controller: this.budgetEditor,
      fiatRate: this.widget.fiatRate.value,
      fiatRates: this.widget.fiatRates.value,
      fixedCurrency: this.fixedCurrency,
      resetFixed: this.widget.request.budget != null,
    );
  }

  /// The requested scopes the app knows how to display, in canonical order.
  List<Scope> knownScopes() {
    final known = {
      for (final id in this.widget.request.scopes)
        if (Scope.fromStringId(s: id) case final scope?) scope,
    };
    return Scope.values.where(known.contains).toList();
  }

  /// [knownScopes], minus those another requested scope already covers,
  /// e.g. `full` alone stands in for every scope.
  List<Scope> displayedScopes() {
    final known = this.knownScopes();
    final covered = {for (final scope in known) ...scope.children()};
    return known.where((scope) => !covered.contains(scope)).toList();
  }

  /// Requested scopes this version of the app doesn't know.
  List<String> unknownScopes() => [
    for (final id in this.widget.request.scopes)
      if (Scope.fromStringId(s: id) == null) id,
  ];

  /// The rows of the access card. Unrecognized scopes block approval, so
  /// if any were requested, the first is the only row.
  List<AccessItem> buildAccessItems() {
    if (this.unknownScopes().firstOrNull case final id?) {
      return [
        (
          icon: LxIcons.warning,
          // The id is chosen by the requester, so quote it to keep it from
          // passing as Lexe's own text.
          title: Text.rich(
            TextSpan(
              children: [
                const TextSpan(text: "Unrecognized scope: "),
                TextSpan(text: '"$id"', style: _monoStyle),
              ],
            ),
          ),
          description: const Text(
            "Unrecognized scopes can't be approved. This scope is either "
            "invalid or not yet supported by this version of Lexe. "
            "Updating Lexe may resolve this.",
          ),
          kind: AccessKind.error,
        ),
      ];
    }

    return [
      for (final scope in this.displayedScopes()) scope.accessItem(),
      if (this.widget.request.permissions case final permissions
          when permissions.isNotEmpty)
        (
          icon: LxIcons.sdk,
          title: const Text("API permissions"),
          description: Text(
            (permissions.toList()..sort()).join("\n"),
            style: _monoStyle,
          ),
          kind: AccessKind.permissions,
        ),
    ];
  }

  Future<void> onApprove() => this.respond(
    CredentialDecision.approve(
      label: this.labelController.text.trim().nonEmpty(),
      expiresAt: this.expiresAtMs.value,
      budget: this.budget(),
    ),
  );

  Future<void> onReject() => this.respond(const CredentialDecision.reject());

  Future<void> respond(CredentialDecision decision) async {
    if (this.pendingDecision.value != null) return;

    this.pendingDecision.value = decision;
    this.errorMessage.value = null;

    final result = await Result.tryFfiAsync(
      () => this.widget.app.respondCredentialRequest(
        connectionString: this.widget.request.connectionString,
        decision: decision,
      ),
    );
    if (!this.mounted) return;

    final String? redirectUri;
    switch (result) {
      case Ok(:final ok):
        redirectUri = ok;
      case Err(:final err):
        error("LexeConnectPage: error responding: ${err.message}");
        this.pendingDecision.value = null;
        this.errorMessage.value = ErrorMessage(
          title: "Error responding to request",
          message: err.message,
        );
        return;
    }

    // A `redirect_uri` response is delivered by opening it in the requester.
    if (redirectUri != null) {
      final opened = await url.open(redirectUri);
      if (!this.mounted) return;
      if (opened.ok != true) {
        this.pendingDecision.value = null;
        this.errorMessage.value = const ErrorMessage(
          title: "Couldn't open the requesting app",
          message: "The response was not delivered.",
        );
        return;
      }
    }

    final flowResult = switch (decision) {
      CredentialDecision_Approve() => LexeConnectFlowResult.approved,
      CredentialDecision_Reject() => LexeConnectFlowResult.rejected,
    };
    info("LexeConnectPage: delivered: $flowResult");

    // After a redirect, the requester's app is in front of this one.
    if (redirectUri == null && flowResult == LexeConnectFlowResult.approved) {
      await showDialog(
        context: this.context,
        builder: (_) => const SuccessCheckmarkModal(label: "Connected"),
      );
      if (!this.mounted) return;
    }

    unawaited(Navigator.of(this.context).maybePop(flowResult));
  }

  @override
  Widget build(BuildContext context) {
    final request = this.widget.request;
    final canApprove = this.unknownScopes().isEmpty;

    return Scaffold(
      appBar: AppBar(
        leadingWidth: Space.appBarLeadingWidth,
        leading: const LxBackButton(isLeading: true),
        actions: const [
          LxCloseButton(kind: LxCloseButtonKind.closeFromRoot),
          SizedBox(width: Space.appBarTrailingPadding),
        ],
      ),
      body: ScrollableSinglePageBody(
        body: [
          RequesterHeader(requester: request.requester),
          const SizedBox(height: Space.s400),

          if (canApprove)
            Padding(
              padding: const EdgeInsets.only(bottom: Space.s200),
              child: PhishingNotice(
                text: "Only approve connections you started yourself.",
                steps: [
                  switch (request.requester) {
                    RequesterDisplay_Verified(:final domain) => TextSpan(
                      children: [
                        const TextSpan(text: "A scammer goes to "),
                        TextSpan(text: domain, style: PhishingNotice.site),
                        const TextSpan(text: " and gets a connection link."),
                      ],
                    ),
                    RequesterDisplay_Unverified() => const TextSpan(
                      text: "A scammer gets a connection link from an app.",
                    ),
                  },
                  const TextSpan(text: "They send the link to you."),
                  const TextSpan(
                    children: [
                      TextSpan(text: "When you approve, "),
                      TextSpan(
                        text: "your wallet",
                        style: PhishingNotice.emphasis,
                      ),
                      TextSpan(text: " gets connected to "),
                      TextSpan(
                        text: "their account",
                        style: PhishingNotice.emphasis,
                      ),
                      TextSpan(text: "."),
                    ],
                  ),
                ],
                conclusion: "If someone sent you this request, reject\u00a0it.",
              ),
            ),

          // Show the warning card when the credential is unbudgeted.
          if (canApprove && request.canSpend)
            ListenableBuilder(
              listenable: this.budgetEditor,
              builder: (context, _) => (this.budget() != null)
                  ? const SizedBox.shrink()
                  : const Padding(
                      padding: EdgeInsets.only(bottom: Space.s200),
                      child: WarningCard(
                        emphasis: "This app can spend your entire balance.",
                        detail: "Set a budget below to limit its spending.",
                      ),
                    ),
            ),

          // Access
          AccessCard(items: this.accessItems),

          if (request.canSpend)
            ListenableBuilder(
              listenable: Listenable.merge([
                this.budgetEditor,
                this.widget.fiatRates,
              ]),
              builder: (context, _) => BudgetCard(
                budget: this.budget(),
                onTap:
                    (canApprove &&
                        this.hasBudgetRate(this.widget.fiatRates.value))
                    ? this.onEditBudget
                    : null,
              ),
            ),

          // Details, read-only if the request can't be approved
          InfoCard(
            header: const Text("Details"),
            bodyPadding: Space.s400,
            children: [
              if (request.account case final account?)
                InfoRow(
                  label: "Account",
                  value: account,
                  bodyPadding: Space.s400,
                ),
              if (canApprove)
                ValueListenableBuilder(
                  valueListenable: this.pendingDecision,
                  builder: (context, pendingDecision, _) =>
                      CredentialDetailRows(
                        expiresAtMs: this.expiresAtMs,
                        requestedExpiresAtMs: request.expiresAt,
                        labelController: this.labelController,
                        enabled: pendingDecision == null,
                      ),
                )
              else ...[
                // In requested order, unrecognized last.
                InfoRow(
                  label: "Scopes",
                  value: [
                    for (final id in request.scopes)
                      if (Scope.fromStringId(s: id) != null) id,
                    ...this.unknownScopes(),
                  ].join(", "),
                  bodyPadding: Space.s400,
                ),
                if (request.permissions case final permissions
                    when permissions.isNotEmpty)
                  InfoRow(
                    label: "Permissions",
                    value: permissions.join(", "),
                    bodyPadding: Space.s400,
                  ),
                InfoRow(
                  label: "Expires",
                  value: formatExpiration(this.expiresAtMs.value),
                  bodyPadding: Space.s400,
                ),
                if (this.labelController.text.trim().nonEmpty()
                    case final label?)
                  InfoRow(
                    label: "Label",
                    value: label,
                    bodyPadding: Space.s400,
                  ),
              ],
            ],
          ),

          // Error
          Padding(
            padding: const EdgeInsets.only(top: Space.s400),
            child: ValueListenableBuilder(
              valueListenable: this.errorMessage,
              builder: (context, errorMessage, _) =>
                  ErrorMessageSection(errorMessage, bodyPadding: Space.s400),
            ),
          ),
        ],
        bottom: Padding(
          padding: const EdgeInsets.only(top: Space.s500),
          child: ValueListenableBuilder(
            valueListenable: this.pendingDecision,
            builder: (context, pendingDecision, _) {
              final isPending = pendingDecision != null;
              return Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  AnimatedFillButton(
                    label: const Text("Approve"),
                    icon: const Icon(LxIcons.next),
                    onTap: (canApprove && !isPending) ? this.onApprove : null,
                    loading: pendingDecision is CredentialDecision_Approve,
                    style: FilledButton.styleFrom(
                      backgroundColor: LxColors.moneyGoUp,
                      foregroundColor: LxColors.grey1000,
                      iconColor: LxColors.grey1000,
                    ),
                  ),
                  const SizedBox(height: Space.s300),
                  SizedBox(
                    width: double.infinity,
                    child: LxOutlinedButton(
                      label: AnimatedSwitcher(
                        duration: const Duration(milliseconds: 150),
                        child: (pendingDecision is CredentialDecision_Reject)
                            ? const SizedBox.square(
                                dimension: Fonts.size400,
                                child: CircularProgressIndicator(
                                  strokeWidth: 2.0,
                                  color: LxColors.clearB200,
                                ),
                              )
                            : const Text("Reject"),
                      ),
                      onTap: isPending ? null : this.onReject,
                    ),
                  ),
                ],
              );
            },
          ),
        ),
      ),
    );
  }
}

/// Scans a LexeConnect QR code, then opens its [LexeConnectPage]. Pops with
/// the delivered [LexeConnectFlowResult], or null if the user backs out.
class LexeConnectScanPage extends StatefulWidget {
  const LexeConnectScanPage({
    super.key,
    required this.app,
    required this.fiatRate,
    required this.fiatRates,
    required this.network,
  });

  final AppHandle app;
  final ValueListenable<FiatRate?> fiatRate;
  final ValueListenable<FiatRates?> fiatRates;
  final Network network;

  @override
  State<LexeConnectScanPage> createState() => _LexeConnectScanPageState();
}

class _LexeConnectScanPageState extends State<LexeConnectScanPage> {
  Future<void> onScan(String text) async {
    final result = await showModalAsyncFlow(
      context: this.context,
      future: this.resolveRequest(text),
      errorBuilder: (context, err) => AlertDialog(
        title: const Text("Issue with LexeConnect QR code"),
        content: Text(err),
        scrollable: true,
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(),
            child: const Text("Close"),
          ),
        ],
      ),
    );
    final request = result?.ok;
    if (!this.mounted || request == null) return;

    final LexeConnectFlowResult? flowResult = await Navigator.of(this.context)
        .push(
          MaterialPageRoute(
            builder: (_) => LexeConnectPage(
              app: this.widget.app,
              fiatRate: this.widget.fiatRate,
              fiatRates: this.widget.fiatRates,
              request: request,
            ),
          ),
        );
    if (!this.mounted || flowResult == null) return;

    await Navigator.of(this.context).maybePop(flowResult);
  }

  Future<Result<CredentialRequest, String>> resolveRequest(String text) async {
    final result = await Result.tryFfiAsync(
      () => this.widget.app.resolveBest(
        network: this.widget.network,
        uriStr: text,
      ),
    );
    return switch (result) {
      Ok(
        ok: BestPaymentUriMethods(
          authMethod: AuthMethod_LexeConnect(:final field0),
        ),
      ) =>
        Ok(field0),
      Ok() => const Err("This QR code isn't a LexeConnect request."),
      Err(:final err) => Err(err.message),
    };
  }

  @override
  Widget build(BuildContext context) => QrScanner(onScan: this.onScan);
}

/// Names the requester and where the credentials will be sent.
///
/// Per the spec's phishing guidance, the heading names only a verified
/// receiving domain, or a requester verified out of band. An unverified
/// requester shows at most its uri's scheme and host, styled apart from a
/// verified domain.
class RequesterHeader extends StatelessWidget {
  const RequesterHeader({super.key, required this.requester});

  final RequesterDisplay requester;

  /// About the height of a two-line heading plus the destination.
  static const double iconSize = Space.s825;

  @override
  Widget build(BuildContext context) {
    final (name, iconUrl, destination) = switch (this.requester) {
      RequesterDisplay_Verified(:final domain, :final branding?) => (
        branding.name,
        branding.iconUrl,
        DestinationRow.verified(domain),
      ),
      RequesterDisplay_Verified(:final domain) => (
        domain,
        null,
        DestinationRow.verified(domain),
      ),
      RequesterDisplay_Unverified(:final schemeHost?) => (
        "An unverified app",
        null,
        DestinationRow.unverified(schemeHost),
      ),
      // Mailbox delivery, which has no receiving domain or uri to show.
      RequesterDisplay_Unverified() => ("An unverified app", null, null),
    };

    return Padding(
      padding: const EdgeInsets.only(top: Space.s400),
      child: Row(
        children: [
          if (iconUrl != null) ...[
            ClipRRect(
              borderRadius: BorderRadius.circular(LxRadius.r300),
              child: Image.network(
                iconUrl,
                width: iconSize,
                height: iconSize,
                fit: BoxFit.cover,
                loadingBuilder: (context, child, progress) => (progress == null)
                    ? child
                    : const ColoredBox(
                        color: LxColors.grey1000,
                        child: SizedBox.square(
                          dimension: iconSize,
                          child: Center(
                            child: SizedBox.square(
                              dimension: Fonts.size400,
                              child: CircularProgressIndicator(
                                strokeWidth: 2.0,
                                color: LxColors.clearB200,
                              ),
                            ),
                          ),
                        ),
                      ),
                // A broken icon shouldn't block the approval.
                errorBuilder: (context, error, stackTrace) =>
                    const SizedBox.square(dimension: iconSize),
              ),
            ),
            const SizedBox(width: Space.s300),
          ],
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                HeadingText(
                  text: "$name wants to connect to your wallet",
                  padding: const EdgeInsets.only(bottom: Space.s200),
                ),
                if (destination != null) destination,
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// Where the credentials will be sent, with a check if Lexe verified it.
class DestinationRow extends StatelessWidget {
  const DestinationRow({super.key, required this.icon, required this.text});

  DestinationRow.verified(String domain, {Key? key})
    : this(
        key: key,
        icon: const Icon(
          LxIcons.completedBadge,
          size: Fonts.size300,
          color: LxColors.moneyGoUp,
        ),
        text: TextSpan(text: domain),
      );

  /// A redirect to a non-https uri, which any app can claim.
  DestinationRow.unverified(String schemeHost, {Key? key})
    : this(
        key: key,
        icon: null,
        text: TextSpan(
          children: [
            const TextSpan(text: "Sent to "),
            // The rest of the uri is chosen by the requester, so it's hidden.
            TextSpan(text: "$schemeHost\u2026", style: _monoStyle),
          ],
        ),
      );

  final Icon? icon;
  final InlineSpan text;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      if (this.icon case final icon?) ...[
        icon,
        const SizedBox(width: Space.s100),
      ],
      Flexible(
        child: Text.rich(
          this.text,
          style: Fonts.fontUI.copyWith(
            color: LxColors.grey600,
            fontSize: Fonts.size300,
            height: 1.2,
          ),
        ),
      ),
    ],
  );
}

/// Monospace for raw ids, keeping the surrounding size and color.
final TextStyle _monoStyle = TextStyle(
  fontFamily: Fonts.fontUIMono.fontFamily,
  fontFamilyFallback: Fonts.fontUIMono.fontFamilyFallback,
);
