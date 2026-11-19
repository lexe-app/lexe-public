/// Extension methods on Dart/Rust FFI types.
library;

import 'package:app_rs_dart/ffi/types.dart'
    show
        ClaimMethod,
        ClaimMethod_LnurlWithdraw,
        Invoice,
        Offer,
        Payment,
        PaymentCreatedIndex,
        PaymentDirection,
        PaymentKind,
        PaymentKind_Invoice,
        PaymentMethod,
        PaymentMethod_Invoice,
        PaymentMethod_LnurlPay,
        PaymentMethod_Offer,
        PaymentMethod_Onchain,
        PaymentRail,
        PaymentRail_Invoice,
        PaymentRail_Offer,
        PaymentRail_Onchain,
        PaymentRail_Spontaneous,
        PaymentRail_Unknown,
        PaymentRail_WaivedFee,
        PaymentStatus,
        PaymentUpdatedIndex,
        ShortPayment;

//
// PaymentCreatedIndex
//

extension PaymentCreatedIndexExt on PaymentCreatedIndex {
  // HACK: parsing the serialized form like this is ugly af.
  String body() {
    final paymentCreatedIndex = this.field0;
    final splitIdx = paymentCreatedIndex.lastIndexOf('_');
    if (splitIdx < 0) {
      return paymentCreatedIndex;
    } else {
      return paymentCreatedIndex.substring(splitIdx + 1);
    }
  }
}

//
// PaymentUpdatedIndex
//

extension PaymentUpdatedIndexExt on PaymentUpdatedIndex? {
  /// Ordering matches Rust's `Option<PaymentUpdatedIndex>`.
  bool operator <(PaymentUpdatedIndex? other) {
    final index = this;
    return other != null &&
        (index == null || index.field0.compareTo(other.field0) < 0);
  }
}

//
// Payment
//

extension PaymentExt on Payment {
  /// The total payment amount, inclusive of fees (`amount + fee`).
  int? get totalSats =>
      this.amountSats != null ? this.amountSats! + this.feesSats : null;

  /// The total payment amount in millisats, inclusive of fees (`amount + fee`).
  int? get totalMsats =>
      this.amountMsats != null ? this.amountMsats! + this.feesMsats : null;

  ShortPayment intoShort() => ShortPayment(
    index: this.index,
    kind: this.kind,
    direction: this.direction,
    amountSats: this.amountSats,
    feesSats: this.feesSats,
    status: this.status,
    description: this.description,
    message: this.message,
    personalNote: this.personalNote,
    createdAt: this.createdAt,
  );

  Payment copyWith({
    PaymentCreatedIndex? index,
    PaymentKind? kind,
    PaymentDirection? direction,
    Invoice? invoice,
    String? offerId,
    Offer? offer,
    String? preimage,
    String? hash,
    String? txid,
    String? replacement,
    int? amountSats,
    int? feesSats,
    int? amountMsats,
    int? feesMsats,
    PaymentStatus? status,
    String? statusStr,
    String? description,
    String? clientPk,
    String? nwcClientPk,
    String? payerName,
    String? message,
    String? personalNote,
    String? metadata,
    int? createdAt,
    int? updatedAt,
    int? finalizedAt,
  }) => Payment(
    index: index ?? this.index,
    kind: kind ?? this.kind,
    direction: direction ?? this.direction,
    invoice: invoice ?? this.invoice,
    offerId: offerId ?? this.offerId,
    offer: offer ?? this.offer,
    preimage: preimage ?? this.preimage,
    hash: hash ?? this.hash,
    txid: txid ?? this.txid,
    replacement: replacement ?? this.replacement,
    amountSats: amountSats ?? this.amountSats,
    feesSats: feesSats ?? this.feesSats,
    amountMsats: amountMsats ?? this.amountMsats,
    feesMsats: feesMsats ?? this.feesMsats,
    status: status ?? this.status,
    statusStr: statusStr ?? this.statusStr,
    description: description ?? this.description,
    clientPk: clientPk ?? this.clientPk,
    nwcClientPk: nwcClientPk ?? this.nwcClientPk,
    payerName: payerName ?? this.payerName,
    message: message ?? this.message,
    personalNote: personalNote ?? this.personalNote,
    metadata: metadata ?? this.metadata,
    createdAt: createdAt ?? this.createdAt,
    updatedAt: updatedAt ?? this.updatedAt,
    finalizedAt: finalizedAt ?? this.finalizedAt,
  );

  bool isPending() => this.status == PaymentStatus.pending;
  bool isPendingNotJunk() => this.isPending() && !this.isJunk();
  bool isFinalized() => this.status != PaymentStatus.pending;
  bool isFinalizedNotJunk() => this.isFinalized() && !this.isJunk();

  // Keep in sync with [`BasicPaymentV1::is_junk()`] in
  // `lexe-common/src/ln/payments.rs`.
  bool isJunk() =>
      // junk amountless invoice
      this.status != PaymentStatus.completed &&
      this.kind is PaymentKind_Invoice &&
      this.direction == PaymentDirection.inbound &&
      (this.amountSats == null || this.noteOrDescription == null);

  /// Returns the best one-line label for this payment.
  String? get noteOrDescription => _noteOrDescription(
    direction: this.direction,
    personalNote: this.personalNote,
    description: this.description,
    message: this.message,
  );

  /// Whether the user can cancel this payment.
  bool get isCancelable => _isCancelable(
    status: this.status,
    direction: this.direction,
    kind: this.kind,
  );
}

/// The best one-line label for a payment. Prefers the user's personal note,
/// then the counterparty-authored field: the payer's message for inbound
/// payments, the recipient's invoice/offer description for outbound payments.
///
/// Keep in sync with `BasicPaymentV2::note_or_description` in
/// `public/lexe-api-core/src/types/payments.rs`.
String? _noteOrDescription({
  required PaymentDirection direction,
  required String? personalNote,
  required String? description,
  required String? message,
}) {
  final (primary, fallback) = switch (direction) {
    PaymentDirection.inbound => (message, description),
    PaymentDirection.outbound ||
    PaymentDirection.info => (description, message),
  };
  for (final s in [personalNote, primary, fallback]) {
    if (s != null && s.isNotEmpty) return s;
  }
  return null;
}

//
// PaymentMethod
//

extension PaymentMethodExt on PaymentMethod {
  PaymentRail rail() => switch (this) {
    PaymentMethod_Onchain() => const PaymentRail_Onchain(),
    PaymentMethod_Invoice() => const PaymentRail_Invoice(),
    PaymentMethod_Offer() => const PaymentRail_Offer(),
    PaymentMethod_LnurlPay() => const PaymentRail_Invoice(),
  };
}

extension PaymentRailExt on PaymentRail {
  bool isLightning() => switch (this) {
    PaymentRail_Onchain() => false,
    PaymentRail_Invoice() ||
    PaymentRail_Offer() ||
    PaymentRail_Spontaneous() => true,
    PaymentRail_WaivedFee() || PaymentRail_Unknown() => false,
  };
}

//
// ClaimMethod
//

extension ClaimMethodExt on ClaimMethod {
  int? fixedAmountSats() => switch (this) {
    ClaimMethod_LnurlWithdraw(:final withdrawRequest) =>
      withdrawRequest.minWithdrawableMsat == withdrawRequest.maxWithdrawableMsat
          ? withdrawRequest.minWithdrawableMsat ~/ 1000
          : null,
  };
}

//
// ShortPayment
//

extension ShortPaymentExt on ShortPayment {
  /// The total payment amount, inclusive of fees (`amount + fee`).
  int? get totalSats =>
      this.amountSats != null ? this.amountSats! + this.feesSats : null;

  /// Returns the best one-line label for this payment.
  String? get noteOrDescription => _noteOrDescription(
    direction: this.direction,
    personalNote: this.personalNote,
    description: this.description,
    message: this.message,
  );

  /// Whether the user can cancel this payment.
  bool get isCancelable => _isCancelable(
    status: this.status,
    direction: this.direction,
    kind: this.kind,
  );
}

/// Whether the user can cancel a payment: an inbound invoice payment which
/// is still pending (unpaid).
///
/// Keep in sync with `PaymentsManager::cancel_payment` in
/// `public/lexe-ln/src/payments/manager.rs`.
bool _isCancelable({
  required PaymentStatus status,
  required PaymentDirection direction,
  required PaymentKind kind,
}) =>
    status == PaymentStatus.pending &&
    direction == PaymentDirection.inbound &&
    kind.rail() is PaymentRail_Invoice;
