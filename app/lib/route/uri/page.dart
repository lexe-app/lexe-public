import 'dart:async' show TimeoutException;

import 'package:app_rs_dart/ffi/api.dart' show FiatRate, FiatRates;
import 'package:app_rs_dart/ffi/app.dart' show AppHandle;
import 'package:app_rs_dart/ffi/types.dart'
    show
        AuthMethod,
        AuthMethod_LexeConnect,
        AuthMethod_LnurlAuth,
        BestPaymentUriMethods,
        ClaimMethod,
        ClaimMethod_LnurlWithdraw,
        PaymentMethod,
        PaymentMethod_Invoice,
        PaymentMethod_LnurlPay,
        PaymentMethod_Offer,
        PaymentMethod_Onchain;
import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/material.dart';
import 'package:lexeapp/clipboard.dart' show LxClipboard;
import 'package:lexeapp/components.dart'
    show
        AnimatedFillButton,
        DirectPageRoute,
        ErrorMessage,
        ErrorMessageSection,
        HeadingText,
        LoadingSpinner,
        LxBackButton,
        LxCloseButton,
        LxCloseButtonKind,
        LxFilledButton,
        MultistepFlow,
        ScrollableSinglePageBody,
        SheetDragHandle,
        StackedButton,
        baseInputDecoration;
import 'package:lexeapp/prelude.dart';
import 'package:lexeapp/route/claim/page.dart' show ClaimPaymentPage;
import 'package:lexeapp/route/claim/state.dart' show ClaimFlowResult;
import 'package:lexeapp/route/lexe_connect.dart'
    show LexeConnectFlowResult, LexeConnectPage;
import 'package:lexeapp/route/lnurl_auth.dart'
    show LnurlAuthFlowResult, LnurlAuthPage;
import 'package:lexeapp/route/scan.dart' show ScanPage;
import 'package:lexeapp/route/send/page.dart' show SendPaymentPage;
import 'package:lexeapp/route/send/state.dart' show SendFlowResult, SendState;
import 'package:lexeapp/route/uri/state.dart';
import 'package:lexeapp/style.dart' show Fonts, LxColors, LxIcons, Space;

class NeedUriPage extends StatelessWidget {
  const NeedUriPage({
    super.key,
    required this.uriFlowCtx,
    required this.startNewFlow,
    required this.expectClaimFlow,
  });

  final NeedUriState uriFlowCtx;
  final bool startNewFlow;
  final bool expectClaimFlow;

  @override
  Widget build(BuildContext context) => (this.startNewFlow)
      ? MultistepFlow<UriFlowResult>(
          builder: (_) => NeedUriPageInner(
            uriFlowCtx: this.uriFlowCtx,
            expectClaimFlow: this.expectClaimFlow,
          ),
        )
      : NeedUriPageInner(
          uriFlowCtx: this.uriFlowCtx,
          expectClaimFlow: this.expectClaimFlow,
        );
}

/// If the user is just hitting the "Send" button with no extra context, then we
/// need to collect a [PaymentUri] of some kind (bitcoin address, LN invoice,
/// etc...)
class NeedUriPageInner extends StatefulWidget {
  const NeedUriPageInner({
    super.key,
    required this.uriFlowCtx,
    required this.expectClaimFlow,
  });

  final NeedUriState uriFlowCtx;
  final bool expectClaimFlow;

  @override
  State<NeedUriPageInner> createState() => _NeedUriPageInnerState();
}

class _NeedUriPageInnerState extends State<NeedUriPageInner> {
  final GlobalKey<FormFieldState<String>> paymentUriFieldKey = GlobalKey();

  final ValueNotifier<bool> isPending = ValueNotifier(false);
  final ValueNotifier<ErrorMessage?> errorMessage = ValueNotifier(null);

  @override
  void dispose() {
    this.errorMessage.dispose();
    this.isPending.dispose();

    super.dispose();
  }

  String header() =>
      this.widget.expectClaimFlow ? "Who's paying us?" : "Who are we paying?";

  String hintText() => this.widget.expectClaimFlow
      ? "lnurl1.. lnurlw.."
      : "bc1.. lnbc1.. bitcoin:..";

  Future<void> onScanPressed() async {
    info("pressed QR scan button");

    final UriFlowResult? flowResult = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (_context) => ScanPage(uriFlowCtx: this.widget.uriFlowCtx),
      ),
    );
    if (!this.mounted || flowResult == null) return;

    // Successfully sent payment -- return result to parent page.
    await Navigator.of(this.context).maybePop(flowResult);
  }

  Future<UriFlowResult?> _handlePaymentMethod(
    PaymentMethod paymentMethod,
  ) async {
    final result = await this.widget.uriFlowCtx.enterSendFlow(paymentMethod);
    if (!this.mounted) return null;

    // Check the results, or show an error on the page.
    final SendState sendCtx;
    switch (result) {
      case Ok(:final ok):
        sendCtx = ok;
      case Err(:final err):
        this.errorMessage.value = ErrorMessage(message: err);
        return null;
    }

    // If we still need an amount, then we have to collect that first.
    // Otherwise, a successful payment preflight means we can go directly to the
    // confirm page.
    final SendFlowResult? flowResult = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (_) => SendPaymentPage(sendCtx: sendCtx, startNewFlow: false),
      ),
    );

    info(
      "NeedUriPage (send): flowResult: $flowResult, mounted: ${this.mounted}",
    );
    if (!this.mounted || flowResult == null) return null;

    return UriFlowResult_Send(flowResult);
  }

  Future<UriFlowResult?> _handleClaimMethod(ClaimMethod claimMethod) async {
    final claimCtx = this.widget.uriFlowCtx.enterClaimFlow(claimMethod);

    final ClaimFlowResult? flowResult = await Navigator.of(this.context).push(
      MaterialPageRoute(
        builder: (_) =>
            ClaimPaymentPage(claimCtx: claimCtx, startNewFlow: false),
      ),
    );
    info(
      "NeedUriPage (claim): flowResult: $flowResult, mounted: ${this.mounted}",
    );
    if (!this.mounted || flowResult == null) return null;

    return UriFlowResult_Claim(flowResult);
  }

  Future<void> onNext() async {
    // Hide error message
    this.errorMessage.value = null;

    // Validate the payment URI field.
    final fieldState = this.paymentUriFieldKey.currentState!;
    if (!fieldState.validate()) return;

    final uriStr = fieldState.value;

    // Don't bother showing an error if the input is empty.
    if (uriStr == null || uriStr.isEmpty) return;

    // Start loading animation
    this.isPending.value = true;

    // Try resolving the payment URI to the "best" payment/claim methods.
    final result = await this.widget.uriFlowCtx.resolve(uriStr);
    if (!this.mounted) return;

    // Check the results
    final BestPaymentUriMethods best;
    switch (result) {
      case Ok(:final ok):
        best = ok;
      case Err(:final err):
        this.isPending.value = false;
        this.errorMessage.value = ErrorMessage(message: err);
        return;
    }

    // Branch accordingly
    final UriFlowResult? flowResult;
    switch ((best.paymentMethod, best.claimMethod, best.authMethod)) {
      case (final paymentMethod?, final claimMethod?, _):
        final UriChoice? userChoice = await SendOrClaimChoiceSheet.show(
          context: this.context,
          paymentMethod: paymentMethod,
          claimMethod: claimMethod,
        );
        if (userChoice == null) {
          this.isPending.value = false;
          return;
        }
        flowResult = switch (userChoice) {
          UriChoice.send => await this._handlePaymentMethod(paymentMethod),
          UriChoice.claim => await this._handleClaimMethod(claimMethod),
        };

      case (final paymentMethod?, _, _):
        flowResult = await this._handlePaymentMethod(paymentMethod);

      case (_, final claimMethod?, _):
        flowResult = await this._handleClaimMethod(claimMethod);

      case (_, _, final authMethod?):
        flowResult = await pushAuthFlow(
          this.context,
          this.widget.uriFlowCtx,
          authMethod,
        );

      case _:
        this.isPending.value = false;
        this.errorMessage.value = ErrorMessage(
          message: "Failed to resolve the URI. This is a bug -- please report.",
        );
        return;
    }
    this.isPending.value = false;
    if (!this.mounted || flowResult == null) return;

    // Successfully processed payment -- return result to parent page.
    await Navigator.of(this.context).maybePop(flowResult);
  }

  /// Called when the user taps the paste button
  Future<void> onPaste() async {
    // Get clipboard text
    final text = await LxClipboard.getText();
    if (!this.mounted) return;
    if (text == null || text.isEmpty) return;

    // Set payment URI field
    this.paymentUriFieldKey.currentState?.didChange(text);
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leadingWidth: Space.appBarLeadingWidth,
        leading: const LxBackButton(isLeading: true),
        actions: [
          IconButton(
            onPressed: this.onScanPressed,
            icon: const Icon(LxIcons.scanDetailed),
          ),
          const SizedBox(width: Space.appBarTrailingPadding),
        ],
      ),
      body: ScrollableSinglePageBody(
        body: [
          HeadingText(text: this.header()),
          const SizedBox(height: Space.s300),

          // Enter payment URI text field
          TextFormField(
            key: this.paymentUriFieldKey,
            autofocus: true,
            maxLines: 1,
            // `visiblePassword` gives ready access to letters + numbers
            keyboardType: TextInputType.visiblePassword,
            textDirection: TextDirection.ltr,
            textInputAction: TextInputAction.next,
            onEditingComplete: this.onNext,
            decoration: baseInputDecoration.copyWith(hintText: this.hintText()),
            style: Fonts.fontUI.copyWith(
              fontSize: Fonts.size700,
              fontVariations: [Fonts.weightMedium],
              // Use unambiguous character alternatives (0OIl1) to avoid
              // confusion in the unfortunate event that a user has to
              // manually type in an address.
              fontFeatures: const [
                Fonts.featDisambugation,
                Fonts.featNoContextualAlts,
              ],
              letterSpacing: -0.5,
              // Add a bit of extra height to make the text area look nicer.
              height: 1.3,
            ),
          ),

          const SizedBox(height: Space.s800),

          // Error parsing, resolving, and/or preflighting payment
          ValueListenableBuilder(
            valueListenable: this.errorMessage,
            builder: (_context, errorMessage, _widget) =>
                ErrorMessageSection(errorMessage),
          ),
        ],

        // Bottom buttons (paste, next ->)
        bottom: Padding(
          padding: const EdgeInsets.only(top: Space.s500),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            mainAxisAlignment: MainAxisAlignment.end,
            children: [
              Row(
                children: [
                  // Paste
                  Expanded(
                    child: GestureDetector(
                      behavior: HitTestBehavior.translucent,
                      onTap: this.onPaste,
                      child: StackedButton(
                        button: LxFilledButton(
                          onTap: this.onPaste,
                          icon: const Center(child: Icon(LxIcons.paste)),
                        ),
                        label: "Paste",
                      ),
                    ),
                  ),
                  const SizedBox(width: Space.s200),
                  // Next ->
                  Expanded(
                    child: ValueListenableBuilder(
                      valueListenable: this.isPending,
                      builder: (_context, isPending, _widget) =>
                          GestureDetector(
                            behavior: HitTestBehavior.translucent,
                            onTap: !isPending ? this.onNext : null,
                            child: StackedButton(
                              button: AnimatedFillButton(
                                label: const Icon(LxIcons.next),
                                icon: const Icon(null),
                                onTap: this.onNext,
                                loading: isPending,
                              ),
                              label: "Next",
                            ),
                          ),
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Opens the send, claim or approval flow for a URI from outside the app.
Future<UriFlowResult?> pushUriFlow({
  required BuildContext context,
  required AppHandle app,
  required Future<Result<BestPaymentUriMethods, String>> best,
  required ValueListenable<FiatRate?> fiatRate,
  required ValueListenable<FiatRates?> fiatRates,
  required Future<Result<NeedUriState, TimeoutException>> uriFlowCtx,
}) async {
  // The page pops with the result of whichever flow it becomes.
  final Object? flowResult = await Navigator.of(context).push(
    DirectPageRoute(
      builder: (_) => OpenUriPage(
        app: app,
        best: best,
        fiatRate: fiatRate,
        fiatRates: fiatRates,
        uriFlowCtx: uriFlowCtx,
      ),
    ),
  );
  info("pushUriFlow: flowResult: $flowResult");

  return switch (flowResult) {
    SendFlowResult() => UriFlowResult_Send(flowResult),
    ClaimFlowResult() => UriFlowResult_Claim(flowResult),
    LexeConnectFlowResult() => UriFlowResult_LexeConnect(flowResult),
    LnurlAuthFlowResult.approved => const UriFlowResult_LnurlAuth(),
    _ => null,
  };
}

/// Shows a spinner while a URI from outside the app loads, then becomes the
/// send, claim or approval flow for it.
class OpenUriPage extends StatefulWidget {
  const OpenUriPage({
    super.key,
    required this.app,
    required this.best,
    required this.fiatRate,
    required this.fiatRates,
    required this.uriFlowCtx,
  });

  final AppHandle app;

  /// The URI, once resolved.
  final Future<Result<BestPaymentUriMethods, String>> best;

  final ValueListenable<FiatRate?> fiatRate;
  final ValueListenable<FiatRates?> fiatRates;

  /// Completes once the node's balance is known.
  final Future<Result<NeedUriState, TimeoutException>> uriFlowCtx;

  @override
  State<OpenUriPage> createState() => _OpenUriPageState();
}

class _OpenUriPageState extends State<OpenUriPage> {
  /// The flow for the URI, or why it failed to load. Null while loading.
  final ValueNotifier<Result<Widget, String>?> flow = ValueNotifier(null);

  @override
  void dispose() {
    this.flow.dispose();
    super.dispose();
  }

  @override
  void initState() {
    super.initState();
    this.load();
  }

  /// False once the user backs out, while the page is still mounted to
  /// animate out.
  bool get isCurrent => ModalRoute.isCurrentOf(this.context) == true;

  Future<void> load() async {
    final flow = await this.loadFlow();
    if (!this.mounted) return;

    // The user canceled
    if (flow == null) {
      if (this.isCurrent) await Navigator.of(this.context).maybePop();
      return;
    }

    if (flow case Err(:final err)) error("OpenUriPage: Failed to open: $err");
    this.flow.value = flow;
  }

  /// Enter the flow for the URI; null on cancel.
  Future<Result<Widget, String>?> loadFlow() async {
    final BestPaymentUriMethods best;
    switch (await this.widget.best) {
      case Ok(:final ok):
        best = ok;
      case Err(:final err):
        return Err(err);
    }

    // An approval needs no balance, so it doesn't wait for the node.
    if (best case BestPaymentUriMethods(
      paymentMethod: null,
      claimMethod: null,
      :final authMethod?,
    )) {
      return Ok(this._authFlow(authMethod));
    }

    final uriFlowCtx = (await this.widget.uriFlowCtx).ok;
    if (uriFlowCtx == null) {
      return const Err("Timed out connecting to your node. Please try again.");
    }

    switch ((best.paymentMethod, best.claimMethod)) {
      case (final paymentMethod?, final claimMethod?):
        if (!this.mounted || !this.isCurrent) return null;
        final UriChoice? userChoice = await SendOrClaimChoiceSheet.show(
          context: this.context,
          paymentMethod: paymentMethod,
          claimMethod: claimMethod,
        );
        return switch (userChoice) {
          UriChoice.send => await this._sendFlow(uriFlowCtx, paymentMethod),
          UriChoice.claim => Ok(this._claimFlow(uriFlowCtx, claimMethod)),
          null => null,
        };

      case (final paymentMethod?, null):
        return this._sendFlow(uriFlowCtx, paymentMethod);

      case (null, final claimMethod?):
        return Ok(this._claimFlow(uriFlowCtx, claimMethod));

      case (null, null):
        return const Err(
          "Failed to resolve the URI. This is a bug -- please report.",
        );
    }
  }

  Future<Result<Widget, String>> _sendFlow(
    NeedUriState uriFlowCtx,
    PaymentMethod paymentMethod,
  ) async {
    final result = await uriFlowCtx.enterSendFlow(paymentMethod);
    return result.map(
      (sendCtx) => SendPaymentPage(sendCtx: sendCtx, startNewFlow: true),
    );
  }

  Widget _claimFlow(NeedUriState uriFlowCtx, ClaimMethod claimMethod) =>
      ClaimPaymentPage(
        claimCtx: uriFlowCtx.enterClaimFlow(claimMethod),
        startNewFlow: true,
      );

  Widget _authFlow(AuthMethod authMethod) => switch (authMethod) {
    AuthMethod_LexeConnect(:final field0) => LexeConnectPage(
      app: this.widget.app,
      fiatRate: this.widget.fiatRate,
      fiatRates: this.widget.fiatRates,
      request: field0,
    ),
    AuthMethod_LnurlAuth(:final field0) => LnurlAuthPage(
      app: this.widget.app,
      request: field0,
    ),
  };

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: this.flow,
    builder: (_context, flow, _widget) {
      final Widget body;
      switch (flow) {
        case Ok(:final ok):
          return ok;
        case Err(:final err):
          body = ScrollableSinglePageBody(
            body: [
              ErrorMessageSection(
                ErrorMessage(title: "Couldn't open link", message: err),
              ),
            ],
          );
        case null:
          body = const Center(child: LoadingSpinner());
      }

      return Scaffold(
        // The app bar has no visible bounds, so the spinner centers on the
        // screen.
        extendBodyBehindAppBar: flow == null,
        // Matches the app bar of the send and claim pages.
        appBar: AppBar(
          leadingWidth: Space.appBarLeadingWidth,
          leading: const LxBackButton(isLeading: true),
          actions: const [
            LxCloseButton(kind: LxCloseButtonKind.closeFromRoot),
            SizedBox(width: Space.appBarTrailingPadding),
          ],
        ),
        body: body,
      );
    },
  );
}

/// Opens the approval page for an [AuthMethod].
Future<UriFlowResult?> pushAuthFlow(
  BuildContext context,
  NeedUriState uriFlowCtx,
  AuthMethod authMethod,
) async {
  final navigator = Navigator.of(context);
  final app = uriFlowCtx.app;
  switch (authMethod) {
    case AuthMethod_LexeConnect(:final field0):
      final LexeConnectFlowResult? flowResult = await navigator.push(
        MaterialPageRoute(
          builder: (_) => LexeConnectPage(
            app: app,
            fiatRate: uriFlowCtx.fiatRate,
            fiatRates: uriFlowCtx.fiatRates,
            request: field0,
          ),
        ),
      );
      info("pushAuthFlow: LexeConnect flowResult: $flowResult");
      return (flowResult != null)
          ? UriFlowResult_LexeConnect(flowResult)
          : null;

    case AuthMethod_LnurlAuth(:final field0):
      final LnurlAuthFlowResult? flowResult = await navigator.push(
        MaterialPageRoute(
          builder: (_) => LnurlAuthPage(app: app, request: field0),
        ),
      );
      info("pushAuthFlow: LNURL-auth flowResult: $flowResult");
      return switch (flowResult) {
        LnurlAuthFlowResult.approved => const UriFlowResult_LnurlAuth(),
        null => null,
      };
  }
}

enum UriChoice { send, claim }

/// A bottom sheet that asks the user to choose between sending or claiming,
/// and pops a [UriChoice] accordingly.
///
/// Currently, only shown when the user scans an LNURL-withdraw with an embedded
/// LNURL-pay via the payLink field.
class SendOrClaimChoiceSheet extends StatelessWidget {
  const SendOrClaimChoiceSheet({
    super.key,
    required this.paymentMethod,
    required this.claimMethod,
  });

  final PaymentMethod paymentMethod;
  final ClaimMethod claimMethod;

  /// Show the sheet and return the user's choice
  static Future<UriChoice?> show({
    required BuildContext context,
    required PaymentMethod paymentMethod,
    required ClaimMethod claimMethod,
  }) => showModalBottomSheet(
    backgroundColor: LxColors.background,
    enableDrag: true,
    isScrollControlled: true,
    isDismissible: true,
    context: context,
    builder: (context) => SendOrClaimChoiceSheet(
      paymentMethod: paymentMethod,
      claimMethod: claimMethod,
    ),
  );

  @override
  Widget build(BuildContext context) {
    final sendKind = switch (this.paymentMethod) {
      PaymentMethod_Onchain() => "onchain",
      PaymentMethod_Invoice() => "invoice",
      PaymentMethod_LnurlPay() => "LNURL",
      PaymentMethod_Offer() => "offer",
    };
    final claimKind = switch (this.claimMethod) {
      ClaimMethod_LnurlWithdraw() => "LNURL",
    };

    // TODO(nicole): could b cuter ):
    return Padding(
      padding: const EdgeInsets.only(
        left: Space.s400,
        right: Space.s400,
        bottom: Space.s700,
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.center,
        spacing: Space.s400,
        children: [
          Padding(
            padding: const EdgeInsets.only(bottom: Space.s500),
            child: const SheetDragHandle(),
          ),
          LxFilledButton(
            onTap: () => Navigator.of(context).pop(UriChoice.send),
            style: FilledButton.styleFrom(
              backgroundColor: LxColors.grey1000,
              foregroundColor: LxColors.foreground,
              iconColor: LxColors.foreground,
              fixedSize: const Size(300.0, Space.s800),
            ),
            label: Text("Pay via $sendKind"),
            icon: const Icon(LxIcons.outbound),
          ),
          LxFilledButton(
            onTap: () => Navigator.of(context).pop(UriChoice.claim),
            style: FilledButton.styleFrom(
              backgroundColor: LxColors.grey1000,
              foregroundColor: LxColors.foreground,
              iconColor: LxColors.foreground,
              fixedSize: const Size(300.0, Space.s800),
            ),
            label: Text("Withdraw via $claimKind"),
            icon: const Icon(LxIcons.inbound),
          ),
          // InfoCard(
          //   children: [
          //     Row(
          //       children: [
          //         Container(
          //           width: Space.s800,
          //           height: Space.s800,
          //           decoration: BoxDecoration(
          //             color: LxColors.foreground,
          //             borderRadius: BorderRadius.circular(LxRadius.r300),
          //             // shape: BoxShape.circle,
          //           ),
          //           child: const Icon(LxIcons.inbound, color: LxColors.background),
          //         ),
          //         Text("Receive via LNURL")
          //       ]
          //     ),
          //   ],
          // ),
        ],
      ),
    );
  }
}
