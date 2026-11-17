import 'package:app_rs_dart/app_rs_dart.dart' as app_rs_dart;
import 'package:app_rs_dart/ffi/api.dart' show FiatRate;
import 'package:app_rs_dart/ffi/types.dart' show Payment;
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lexeapp/design_mode/mocks.dart' as mocks;
import 'package:lexeapp/route/payment_detail.dart'
    show PaymentDetailBottomSheet, PaymentDetailPageInner;
import 'package:lexeapp/settings.dart' show LxSettings;

Widget buildPaymentDetail(Payment payment) {
  final app = mocks.MockAppHandle(
    balance: mocks.balanceDefault,
    payments: [payment],
    channels: const [],
  );

  return MaterialApp(
    home: PaymentDetailPageInner(
      app: app,
      settings: LxSettings(app.settingsDb()),
      payment: ValueNotifier(payment),
      paymentDateUpdates: ValueNotifier(
        DateTime.fromMillisecondsSinceEpoch(payment.createdAt, isUtc: true),
      ),
      fiatRate: ValueNotifier(const FiatRate(fiat: "USD", rate: 100000.0)),
      isSyncing: ValueNotifier(false),
      triggerRefresh: () {},
    ),
  );
}

Widget buildPaymentDetailBottomSheet(Payment payment) => MaterialApp(
  home: Scaffold(
    body: PaymentDetailBottomSheet(
      payment: ValueNotifier(payment),
      fiatRate: ValueNotifier(const FiatRate(fiat: "USD", rate: 100000.0)),
    ),
  ),
);

Payment _paymentWithPayerFields(
  Payment base, {
  String? payerName,
  String? message,
}) {
  return Payment(
    index: base.index,
    kind: base.kind,
    direction: base.direction,
    invoice: base.invoice,
    offerId: base.offerId,
    offer: base.offer,
    txid: base.txid,
    replacement: base.replacement,
    amountSats: base.amountSats,
    feesSats: base.feesSats,
    amountMsats: base.amountMsats,
    feesMsats: base.feesMsats,
    status: base.status,
    statusStr: base.statusStr,
    description: base.description,
    payerName: payerName ?? base.payerName,
    message: message ?? base.message,
    personalNote: base.personalNote,
    metadata: base.metadata,
    createdAt: base.createdAt,
    updatedAt: base.updatedAt,
    finalizedAt: base.finalizedAt,
  );
}

void main() {
  setUpAll(() async {
    await app_rs_dart.init();
  });

  testWidgets("outbound offer shows payer note as message to recipient", (
    tester,
  ) async {
    await tester.pumpWidget(
      buildPaymentDetail(mocks.dummyOfferOutboundPayment01),
    );

    expect(find.text("Message to recipient"), findsOneWidget);
    expect(find.text("Payer note"), findsNothing);
    expect(find.text("From"), findsNothing);
    expect(find.text("Thanks for building this project."), findsOneWidget);
  });

  testWidgets("inbound offer keeps payer info labels", (tester) async {
    await tester.pumpWidget(
      buildPaymentDetail(mocks.dummyOfferInboundPayment01),
    );

    expect(find.text("From"), findsOneWidget);
    expect(find.text("Message from sender"), findsOneWidget);
    expect(find.text("Message to recipient"), findsNothing);
    expect(find.text("satoshi@bitcoin.org"), findsOneWidget);
    expect(find.textContaining("Thanks for the coffee!"), findsOneWidget);
  });

  testWidgets("outbound invoice shows payer note without offer kind", (
    tester,
  ) async {
    final payment = _paymentWithPayerFields(
      mocks.dummyInvoiceOutboundCompleted01,
      message: "Thanks for the lunch!",
    );

    await tester.pumpWidget(buildPaymentDetail(payment));

    expect(find.text("Message to recipient"), findsOneWidget);
    expect(find.text("Payer note"), findsNothing);
    expect(find.text("Thanks for the lunch!"), findsOneWidget);
  });

  /// Scroll to the end of the page, which starts out below the fold.
  Future<void> scrollToEnd(WidgetTester tester) async {
    final scrollable = tester.state<ScrollableState>(
      find
          .descendant(
            of: find.byType(CustomScrollView),
            matching: find.byType(Scrollable),
          )
          .first,
    );
    scrollable.position.jumpTo(scrollable.position.maxScrollExtent);
    await tester.pump();
  }

  /// Scroll to the bottom buttons, which start out below the fold.
  Future<void> scrollToBottomButtons(WidgetTester tester) async {
    await scrollToEnd(tester);
    expect(find.text("Payment details"), findsOneWidget);
  }

  testWidgets("pending inbound invoice shows cancel payment button", (
    tester,
  ) async {
    await tester.pumpWidget(
      buildPaymentDetail(mocks.dummyLnInvoiceInboundPendingToComplete),
    );
    await scrollToBottomButtons(tester);

    expect(find.text("Cancel payment"), findsOneWidget);
  });

  testWidgets("completed inbound invoice hides cancel payment button", (
    tester,
  ) async {
    await tester.pumpWidget(
      buildPaymentDetail(mocks.dummyInvoiceInboundCompleted01),
    );
    await scrollToBottomButtons(tester);

    expect(find.text("Cancel payment"), findsNothing);
  });

  testWidgets("inbound invoice shows payer identity without offer kind", (
    tester,
  ) async {
    final payment = _paymentWithPayerFields(
      mocks.dummyInvoiceInboundCompleted01,
      payerName: "satoshi@bitcoin.org",
      message: "Thanks for the coffee!",
    );

    await tester.pumpWidget(buildPaymentDetail(payment));

    expect(find.text("From"), findsOneWidget);
    expect(find.text("Message from sender"), findsOneWidget);
    expect(find.text("Message to recipient"), findsNothing);
    expect(find.text("satoshi@bitcoin.org"), findsOneWidget);
    expect(find.text("Thanks for the coffee!"), findsOneWidget);
  });

  testWidgets("payment details show metadata", (tester) async {
    const payment = mocks.dummyInvoiceOutboundCompleted01;
    await tester.pumpWidget(buildPaymentDetailBottomSheet(payment));
    await scrollToEnd(tester);

    expect(find.text("Metadata"), findsOneWidget);
    expect(find.text('{"comment":"Great post!"}'), findsOneWidget);
  });

  testWidgets("payment details hide missing metadata", (tester) async {
    const payment = mocks.dummyInvoiceInboundCompleted01;
    await tester.pumpWidget(buildPaymentDetailBottomSheet(payment));
    await scrollToEnd(tester);

    expect(find.text("Invoice"), findsOneWidget);
    expect(find.text("Metadata"), findsNothing);
  });
}
