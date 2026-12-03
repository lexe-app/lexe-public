// Send payment flow states and types

// ignore_for_file: camel_case_types

import 'package:app_rs_dart/ffi/api.dart'
    show
        Balance,
        FiatRate,
        FiatRates,
        PayInvoicePreflightRequest,
        PayInvoicePreflightResponse,
        PayInvoiceRequest,
        PayOfferPreflightRequest,
        PayOfferPreflightResponse,
        PayOfferRequest,
        PayOnchainPreflightRequest,
        PayOnchainPreflightResponse,
        PayOnchainRequest;
import 'package:app_rs_dart/ffi/app.dart';
import 'package:app_rs_dart/ffi/types.dart'
    show
        ClientPaymentId,
        ConfirmationPriority,
        Invoice,
        Network,
        Offer,
        Onchain,
        Payment,
        PaymentDirection,
        PaymentKind,
        PaymentKind_HumanBitcoinAddress,
        PaymentKind_Invoice,
        PaymentKind_LightningAddress,
        PaymentKind_Offer,
        PaymentKind_Onchain,
        PaymentMethod,
        PaymentMethod_Invoice,
        PaymentMethod_LnurlPay,
        PaymentMethod_Offer,
        PaymentMethod_Onchain,
        PaymentStatus;
import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/material.dart' show immutable;
import 'package:lexeapp/prelude.dart';

/// The outcome of a successful send flow.
@immutable
final class SendFlowResult {
  const SendFlowResult({required this.payment});

  /// We return an "unsynced" Payment from the send flow.
  ///
  /// It's not the canonical version in the node, rather it's generated locally.
  /// After sending a payment, we need to show something reasonable on the
  /// payment page until we actually sync the canonical Payment from the node to
  /// the local DB.
  final Payment payment;

  @override
  String toString() => "(${payment.kind}, ${payment.index})";
}

/// An enum containing all the different major states for the outbound send
/// payment flow (see: `app/lib/route/send/page.dart`).
@immutable
sealed class SendState {}

/// State needed when we've resolved a "best" [PaymentMethod], but still need
/// to collect an amount from the user.
@immutable
class SendState_NeedAmount implements SendState {
  const SendState_NeedAmount({
    required this.app,
    required this.configNetwork,
    required this.balance,
    required this.clientPaymentId,
    required this.fiatRate,
    required this.fiatRates,
    required this.paymentMethod,
  });

  final AppHandle app;
  final Network configNetwork;
  final Balance balance;
  final ClientPaymentId clientPaymentId;
  final ValueListenable<FiatRate?> fiatRate;
  final ValueListenable<FiatRates?> fiatRates;

  /// The current payment method (onchain send, BOLT11 invoice send, BOLT12
  /// offer send) and associated details, like amount or description.
  ///
  /// If we're just hitting the "Send" button on the main wallet page, this will
  /// be null.
  /// Otherwise, this will be non-null if we're coming from a QR code scan or
  /// URI open.
  final PaymentMethod paymentMethod;

  /// Returns Some amount if this payment method already has an amount attached
  /// and can be preflighted immediately.
  int? canPreflightImmediately() => switch (this.paymentMethod) {
    PaymentMethod_Onchain(:final field0) => field0.amountSats,
    PaymentMethod_Invoice(:final field0) => field0.amountSats,
    PaymentMethod_Offer(:final field0) => field0.bip321AmountSats,
    PaymentMethod_LnurlPay(:final field0) =>
      field0.payRequest.minSendableMsat == field0.payRequest.maxSendableMsat
          ? field0.payRequest.minSendableMsat ~/ 1000
          : null,
  };

  /// Using the current [PaymentMethod], preflight the payment with the given
  /// amount. An optional [message] can be sent to the recipient.
  Future<FfiResult<SendState_Preflighted>> preflight(
    final int amountSats, {
    required final FiatRate? fiatRate,
    final String? message,
  }) async {
    final paymentMethod = this.paymentMethod;

    final PreflightedPayment preflighted;
    switch (paymentMethod) {
      // Onchain
      case PaymentMethod_Onchain(:final field0):
        final onchain = field0;

        final req = PayOnchainPreflightRequest(
          clientPaymentId: this.clientPaymentId,
          address: onchain.address,
          amountSats: amountSats,
        );

        final result = await Result.tryFfiAsync(
          () => this.app.payOnchainPreflight(req: req),
        );

        switch (result) {
          case Ok(:final ok):
            preflighted = PreflightedPayment_Onchain(
              onchain: onchain,
              amountSats: amountSats,
              preflight: ok,
            );
          case Err(:final err):
            return Err(err);
        }

      // BOLT11 Invoice
      case PaymentMethod_Invoice(:final field0):
        final invoice = field0;

        final req = PayInvoicePreflightRequest(
          invoice: invoice.string,
          fallbackAmountSats: (invoice.amountSats == null) ? amountSats : null,
          kind: const PaymentKind_Invoice(),
        );

        final result = await Result.tryFfiAsync(
          () => this.app.payInvoicePreflight(req: req),
        );

        switch (result) {
          case Ok(:final ok):
            preflighted = PreflightedPayment_Invoice(
              invoice: invoice,
              amountSats: amountSats,
              preflight: ok,
              // The recipient already received the URI's comment.
              message: invoice.lud12Comment,
            );
          case Err(:final err):
            return Err(err);
        }

      // BOLT12 Offer
      case PaymentMethod_Offer(:final field0):
        final offer = field0;
        final req = PayOfferPreflightRequest(
          clientPaymentId: this.clientPaymentId,
          offer: offer.string,
          amountSats: amountSats,
          payerNote: message,
        );

        final result = await Result.tryFfiAsync(
          () => this.app.payOfferPreflight(req: req),
        );

        switch (result) {
          case Ok(:final ok):
            preflighted = PreflightedPayment_Offer(
              offer: offer,
              amountSats: amountSats,
              preflight: ok,
              message: message,
              humanBitcoinAddress: offer.humanBitcoinAddress,
            );
          case Err(:final err):
            return Err(err);
        }

      case PaymentMethod_LnurlPay(:final field0):
        final lnurlPay = field0;
        final result = await Result.tryFfiAsync(
          () => this.app.resolveLnurlPayRequest(
            req: lnurlPay.payRequest,
            amountMsats: amountSats * 1000,
            comment: message,
          ),
        );

        final Invoice invoice;
        switch (result) {
          case Ok(:final ok):
            invoice = ok;
          case Err(:final err):
            return Err(err);
        }

        final lightningAddress = lnurlPay.lightningAddress;
        final req = PayInvoicePreflightRequest(
          invoice: invoice.string,
          fallbackAmountSats: (invoice.amountSats == null) ? amountSats : null,
          kind: (lightningAddress != null)
              ? const PaymentKind_LightningAddress()
              : const PaymentKind_Invoice(),
        );

        final preflightResult = await Result.tryFfiAsync(
          () => this.app.payInvoicePreflight(req: req),
        );

        switch (preflightResult) {
          case Ok(:final ok):
            preflighted = PreflightedPayment_Invoice(
              invoice: invoice,
              amountSats: amountSats,
              preflight: ok,
              message: message,
              sendTo:
                  lightningAddress ??
                  lnurlPay.payRequest.metadata.email ??
                  lnurlPay.payRequest.metadata.identifier,
              lightningAddress: lightningAddress,
            );
          case Err(:final err):
            return Err(err);
        }
    }

    return Ok(
      SendState_Preflighted(
        app: this.app,
        configNetwork: this.configNetwork,
        balance: this.balance,
        clientPaymentId: this.clientPaymentId,
        fiatRate: fiatRate,
        preflightedPayment: preflighted,
      ),
    );
  }
}

/// State after we've successfully preflighted a payment and are just waiting
/// for the user to confirm (and maybe tweak the note or fee priority).
@immutable
class SendState_Preflighted implements SendState {
  const SendState_Preflighted({
    required this.app,
    required this.configNetwork,
    required this.balance,
    required this.clientPaymentId,
    required this.fiatRate,
    required this.preflightedPayment,
  });

  final AppHandle app;
  final Network configNetwork;
  final Balance balance;
  final ClientPaymentId clientPaymentId;
  final FiatRate? fiatRate;

  final PreflightedPayment preflightedPayment;

  /// The user is now confirming/sending this payment
  Future<FfiResult<SendFlowResult>> pay(
    final String? personalNote,
    // Only used for Onchain
    final ConfirmationPriority? confPriority,
  ) async {
    final preflighted = this.preflightedPayment;
    return switch (preflighted) {
      PreflightedPayment_Onchain() => await this.payOnchain(
        preflighted,
        personalNote,
        confPriority!,
      ),
      PreflightedPayment_Invoice() => await this.payInvoice(
        preflighted,
        personalNote,
      ),
      PreflightedPayment_Offer() => await this.payOffer(
        preflighted,
        personalNote,
      ),
    };
  }

  Future<FfiResult<SendFlowResult>> payOnchain(
    final PreflightedPayment_Onchain preflighted,
    final String? personalNote,
    final ConfirmationPriority confPriority,
  ) async {
    final req = PayOnchainRequest(
      clientPaymentId: this.clientPaymentId,
      address: preflighted.onchain.address,
      amountSats: preflighted.amountSats,
      priority: confPriority,
      personalNote: personalNote,
    );

    final preflight = preflighted.preflight;
    final estimatedFee = switch (confPriority) {
      ConfirmationPriority.high => preflight.high ?? preflight.normal,
      ConfirmationPriority.normal => preflight.normal,
      ConfirmationPriority.background => preflight.background,
    };

    final res = await Result.tryFfiAsync(() => this.app.payOnchain(req: req));
    final now = DateTime.now().toUtc().millisecondsSinceEpoch;
    return res.map(
      (resp) => SendFlowResult(
        payment: Payment(
          index: resp.index,
          kind: const PaymentKind_Onchain(),
          direction: PaymentDirection.outbound,
          status: PaymentStatus.pending,
          statusStr: "syncing from node",
          personalNote: personalNote,

          // Choose some reasonable values until we can get these from the
          // response.

          // TODO(phlip9): get this from resp/index
          createdAt: now,
          updatedAt: now,
          // TODO(phlip9): get from resp
          amountSats: preflighted.amountSats,
          // TODO(phlip9): get from resp
          feesSats: estimatedFee.amountSats,
          amountMsats: preflighted.amountSats * 1000,
          feesMsats: estimatedFee.amountSats * 1000,
        ),
      ),
    );
  }

  Future<FfiResult<SendFlowResult>> payInvoice(
    final PreflightedPayment_Invoice preflighted,
    final String? personalNote,
  ) async {
    final PaymentKind kind = preflighted.kind();

    final req = PayInvoiceRequest(
      invoice: preflighted.invoice.string,
      fallbackAmountSats: (preflighted.invoice.amountSats == null)
          ? preflighted.amountSats
          : null,
      lud12Comment: preflighted.message,
      personalNote: personalNote,
      kind: kind,
      ldkRoute: preflighted.preflight.ldkRoute,
    );

    final res = await Result.tryFfiAsync(() => this.app.payInvoice(req: req));
    final now = DateTime.now().toUtc().millisecondsSinceEpoch;
    return res.map(
      (resp) => SendFlowResult(
        payment: Payment(
          index: resp.index,
          kind: kind,
          direction: PaymentDirection.outbound,
          status: PaymentStatus.pending,
          statusStr: "syncing from node",
          invoice: preflighted.invoice,
          description: preflighted.invoice.description,
          personalNote: personalNote,

          // Choose some reasonable values until we can get these from the
          // response.

          // TODO(phlip9): get from resp/index
          createdAt: now,
          updatedAt: now,
          // TODO(phlip9): get from resp
          amountSats: preflighted.preflight.amountSats,
          // TODO(phlip9): get from resp
          feesSats: preflighted.preflight.feesSats,
          amountMsats: preflighted.preflight.amountSats * 1000,
          feesMsats: preflighted.preflight.feesSats * 1000,
        ),
      ),
    );
  }

  Future<FfiResult<SendFlowResult>> payOffer(
    final PreflightedPayment_Offer preflighted,
    final String? personalNote,
  ) async {
    final PaymentKind kind = preflighted.kind();

    final req = PayOfferRequest(
      clientPaymentId: this.clientPaymentId,
      offer: preflighted.offer.string,
      amountSats: preflighted.amountSats,
      payerNote: preflighted.message,
      personalNote: personalNote,
      kind: kind,
      invoice: preflighted.preflight.invoice,
      ldkRoute: preflighted.preflight.ldkRoute,
    );

    final res = await Result.tryFfiAsync(() => this.app.payOffer(req: req));
    final now = DateTime.now().toUtc().millisecondsSinceEpoch;
    return res.map(
      (resp) => SendFlowResult(
        payment: Payment(
          index: resp.index,
          kind: kind,
          direction: PaymentDirection.outbound,
          status: PaymentStatus.pending,
          statusStr: "syncing from node",
          offer: preflighted.offer,
          description: preflighted.offer.description,
          message: preflighted.message,
          personalNote: personalNote,

          // Choose some reasonable values until we can get these from the
          // response.

          // TODO(phlip9): get from resp/index
          createdAt: now,
          updatedAt: now,
          // TODO(phlip9): get from resp
          amountSats: preflighted.preflight.amountSats,
          // TODO(phlip9): get from resp
          feesSats: preflighted.preflight.feesSats,
          amountMsats: preflighted.preflight.amountSats * 1000,
          feesMsats: preflighted.preflight.feesSats * 1000,
        ),
      ),
    );
  }
}

/// A preflighted [PaymentMethod] -- the user's node has made sure the payment
/// checks out and is ready to send, without actually sending it.
///
/// For example, an [Onchain] payment will check against our balance and get
/// network fee estimates, while an [Invoice] will check our balance and
/// liquidity, then find a route and get a fee estimate.
@immutable
sealed class PreflightedPayment {
  PaymentKind kind();
}

@immutable
class PreflightedPayment_Invoice implements PreflightedPayment {
  const PreflightedPayment_Invoice({
    required this.invoice,
    required this.amountSats,
    required this.preflight,
    this.message,
    this.sendTo,
    this.lightningAddress,
  });

  final Invoice invoice;
  final int amountSats;
  final PayInvoicePreflightResponse preflight;

  /// Message sent to the recipient.
  final String? message;
  final String? sendTo;

  /// The Lightning Address (`user@domain`) this invoice was resolved from, if
  /// any. If set, the payment will have payment kind `LightningAddress`.
  final String? lightningAddress;

  @override
  PaymentKind kind() => (this.lightningAddress != null)
      ? const PaymentKind_LightningAddress()
      : const PaymentKind_Invoice();
}

@immutable
class PreflightedPayment_Onchain implements PreflightedPayment {
  const PreflightedPayment_Onchain({
    required this.onchain,
    required this.amountSats,
    required this.preflight,
  });

  final Onchain onchain;
  final int amountSats;
  final PayOnchainPreflightResponse preflight;

  @override
  PaymentKind kind() => const PaymentKind_Onchain();
}

class PreflightedPayment_Offer implements PreflightedPayment {
  const PreflightedPayment_Offer({
    required this.offer,
    required this.amountSats,
    required this.preflight,
    required this.message,
    this.humanBitcoinAddress,
  });

  final Offer offer;
  final int amountSats;
  final PayOfferPreflightResponse preflight;
  final String? message;

  /// The Human Bitcoin Address (BIP353, `₿user@domain`) this offer was resolved
  /// from, if any. If set, the payment will have kind `HumanBitcoinAddress`.
  final String? humanBitcoinAddress;

  @override
  PaymentKind kind() => (this.humanBitcoinAddress != null)
      ? const PaymentKind_HumanBitcoinAddress()
      : const PaymentKind_Offer();
}
