// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'api.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// dart format off
T _$identity<T>(T value) => value;
/// @nodoc
mixin _$Balance {

 int get totalSats; int get onchainSats; int get lightningSats; int get lightningUsableSats; int get lightningMaxSendableSats;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is Balance&&(identical(other.totalSats, totalSats) || other.totalSats == totalSats)&&(identical(other.onchainSats, onchainSats) || other.onchainSats == onchainSats)&&(identical(other.lightningSats, lightningSats) || other.lightningSats == lightningSats)&&(identical(other.lightningUsableSats, lightningUsableSats) || other.lightningUsableSats == lightningUsableSats)&&(identical(other.lightningMaxSendableSats, lightningMaxSendableSats) || other.lightningMaxSendableSats == lightningMaxSendableSats));
}


@override
int get hashCode => Object.hash(runtimeType,totalSats,onchainSats,lightningSats,lightningUsableSats,lightningMaxSendableSats);

@override
String toString() {
  return 'Balance(totalSats: $totalSats, onchainSats: $onchainSats, lightningSats: $lightningSats, lightningUsableSats: $lightningUsableSats, lightningMaxSendableSats: $lightningMaxSendableSats)';
}


}





/// @nodoc


class _Balance implements Balance {
  const _Balance({required this.totalSats, required this.onchainSats, required this.lightningSats, required this.lightningUsableSats, required this.lightningMaxSendableSats});
  

@override final  int totalSats;
@override final  int onchainSats;
@override final  int lightningSats;
@override final  int lightningUsableSats;
@override final  int lightningMaxSendableSats;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _Balance&&(identical(other.totalSats, totalSats) || other.totalSats == totalSats)&&(identical(other.onchainSats, onchainSats) || other.onchainSats == onchainSats)&&(identical(other.lightningSats, lightningSats) || other.lightningSats == lightningSats)&&(identical(other.lightningUsableSats, lightningUsableSats) || other.lightningUsableSats == lightningUsableSats)&&(identical(other.lightningMaxSendableSats, lightningMaxSendableSats) || other.lightningMaxSendableSats == lightningMaxSendableSats));
}


@override
int get hashCode => Object.hash(runtimeType,totalSats,onchainSats,lightningSats,lightningUsableSats,lightningMaxSendableSats);

@override
String toString() {
  return 'Balance(totalSats: $totalSats, onchainSats: $onchainSats, lightningSats: $lightningSats, lightningUsableSats: $lightningUsableSats, lightningMaxSendableSats: $lightningMaxSendableSats)';
}


}




/// @nodoc
mixin _$CancelPaymentRequest {

 PaymentCreatedIndex get index;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is CancelPaymentRequest&&(identical(other.index, index) || other.index == index));
}


@override
int get hashCode => Object.hash(runtimeType,index);

@override
String toString() {
  return 'CancelPaymentRequest(index: $index)';
}


}





/// @nodoc


class _CancelPaymentRequest implements CancelPaymentRequest {
  const _CancelPaymentRequest({required this.index});
  

@override final  PaymentCreatedIndex index;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _CancelPaymentRequest&&(identical(other.index, index) || other.index == index));
}


@override
int get hashCode => Object.hash(runtimeType,index);

@override
String toString() {
  return 'CancelPaymentRequest(index: $index)';
}


}




/// @nodoc
mixin _$CloseChannelPreflightResponse {

 int get feeEstimateSats;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is CloseChannelPreflightResponse&&(identical(other.feeEstimateSats, feeEstimateSats) || other.feeEstimateSats == feeEstimateSats));
}


@override
int get hashCode => Object.hash(runtimeType,feeEstimateSats);

@override
String toString() {
  return 'CloseChannelPreflightResponse(feeEstimateSats: $feeEstimateSats)';
}


}





/// @nodoc


class _CloseChannelPreflightResponse implements CloseChannelPreflightResponse {
  const _CloseChannelPreflightResponse({required this.feeEstimateSats});
  

@override final  int feeEstimateSats;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _CloseChannelPreflightResponse&&(identical(other.feeEstimateSats, feeEstimateSats) || other.feeEstimateSats == feeEstimateSats));
}


@override
int get hashCode => Object.hash(runtimeType,feeEstimateSats);

@override
String toString() {
  return 'CloseChannelPreflightResponse(feeEstimateSats: $feeEstimateSats)';
}


}




/// @nodoc
mixin _$CloseChannelRequest {

 String get channelId;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is CloseChannelRequest&&(identical(other.channelId, channelId) || other.channelId == channelId));
}


@override
int get hashCode => Object.hash(runtimeType,channelId);

@override
String toString() {
  return 'CloseChannelRequest(channelId: $channelId)';
}


}





/// @nodoc


class _CloseChannelRequest implements CloseChannelRequest {
  const _CloseChannelRequest({required this.channelId});
  

@override final  String channelId;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _CloseChannelRequest&&(identical(other.channelId, channelId) || other.channelId == channelId));
}


@override
int get hashCode => Object.hash(runtimeType,channelId);

@override
String toString() {
  return 'CloseChannelRequest(channelId: $channelId)';
}


}




/// @nodoc
mixin _$CreateClientRequest {

 int? get expiresAt; String? get label; List<Scope> get scopes; Budget? get budget;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is CreateClientRequest&&(identical(other.expiresAt, expiresAt) || other.expiresAt == expiresAt)&&(identical(other.label, label) || other.label == label)&&const DeepCollectionEquality().equals(other.scopes, scopes)&&(identical(other.budget, budget) || other.budget == budget));
}


@override
int get hashCode => Object.hash(runtimeType,expiresAt,label,const DeepCollectionEquality().hash(scopes),budget);

@override
String toString() {
  return 'CreateClientRequest(expiresAt: $expiresAt, label: $label, scopes: $scopes, budget: $budget)';
}


}





/// @nodoc


class _CreateClientRequest implements CreateClientRequest {
  const _CreateClientRequest({this.expiresAt, this.label, required final  List<Scope> scopes, this.budget}): _scopes = scopes;
  

@override final  int? expiresAt;
@override final  String? label;
 final  List<Scope> _scopes;
@override List<Scope> get scopes {
  if (_scopes is EqualUnmodifiableListView) return _scopes;
  // ignore: implicit_dynamic_type
  return EqualUnmodifiableListView(_scopes);
}

@override final  Budget? budget;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _CreateClientRequest&&(identical(other.expiresAt, expiresAt) || other.expiresAt == expiresAt)&&(identical(other.label, label) || other.label == label)&&const DeepCollectionEquality().equals(other._scopes, _scopes)&&(identical(other.budget, budget) || other.budget == budget));
}


@override
int get hashCode => Object.hash(runtimeType,expiresAt,label,const DeepCollectionEquality().hash(_scopes),budget);

@override
String toString() {
  return 'CreateClientRequest(expiresAt: $expiresAt, label: $label, scopes: $scopes, budget: $budget)';
}


}




/// @nodoc
mixin _$CreateClientResponse {

 String get pubkey; String get credentials;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is CreateClientResponse&&(identical(other.pubkey, pubkey) || other.pubkey == pubkey)&&(identical(other.credentials, credentials) || other.credentials == credentials));
}


@override
int get hashCode => Object.hash(runtimeType,pubkey,credentials);

@override
String toString() {
  return 'CreateClientResponse(pubkey: $pubkey, credentials: $credentials)';
}


}





/// @nodoc


class _CreateClientResponse implements CreateClientResponse {
  const _CreateClientResponse({required this.pubkey, required this.credentials});
  

@override final  String pubkey;
@override final  String credentials;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _CreateClientResponse&&(identical(other.pubkey, pubkey) || other.pubkey == pubkey)&&(identical(other.credentials, credentials) || other.credentials == credentials));
}


@override
int get hashCode => Object.hash(runtimeType,pubkey,credentials);

@override
String toString() {
  return 'CreateClientResponse(pubkey: $pubkey, credentials: $credentials)';
}


}




/// @nodoc
mixin _$CreateInvoiceRequest {

 int get expirySecs; int? get amountSats; String? get description; String? get personalNote; PaymentKind get kind;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is CreateInvoiceRequest&&(identical(other.expirySecs, expirySecs) || other.expirySecs == expirySecs)&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.description, description) || other.description == description)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote)&&(identical(other.kind, kind) || other.kind == kind));
}


@override
int get hashCode => Object.hash(runtimeType,expirySecs,amountSats,description,personalNote,kind);

@override
String toString() {
  return 'CreateInvoiceRequest(expirySecs: $expirySecs, amountSats: $amountSats, description: $description, personalNote: $personalNote, kind: $kind)';
}


}





/// @nodoc


class _CreateInvoiceRequest implements CreateInvoiceRequest {
  const _CreateInvoiceRequest({required this.expirySecs, this.amountSats, this.description, this.personalNote, required this.kind});
  

@override final  int expirySecs;
@override final  int? amountSats;
@override final  String? description;
@override final  String? personalNote;
@override final  PaymentKind kind;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _CreateInvoiceRequest&&(identical(other.expirySecs, expirySecs) || other.expirySecs == expirySecs)&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.description, description) || other.description == description)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote)&&(identical(other.kind, kind) || other.kind == kind));
}


@override
int get hashCode => Object.hash(runtimeType,expirySecs,amountSats,description,personalNote,kind);

@override
String toString() {
  return 'CreateInvoiceRequest(expirySecs: $expirySecs, amountSats: $amountSats, description: $description, personalNote: $personalNote, kind: $kind)';
}


}




/// @nodoc
mixin _$CreateInvoiceResponse {

 Invoice get invoice;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is CreateInvoiceResponse&&(identical(other.invoice, invoice) || other.invoice == invoice));
}


@override
int get hashCode => Object.hash(runtimeType,invoice);

@override
String toString() {
  return 'CreateInvoiceResponse(invoice: $invoice)';
}


}





/// @nodoc


class _CreateInvoiceResponse implements CreateInvoiceResponse {
  const _CreateInvoiceResponse({required this.invoice});
  

@override final  Invoice invoice;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _CreateInvoiceResponse&&(identical(other.invoice, invoice) || other.invoice == invoice));
}


@override
int get hashCode => Object.hash(runtimeType,invoice);

@override
String toString() {
  return 'CreateInvoiceResponse(invoice: $invoice)';
}


}




/// @nodoc
mixin _$CreateOfferRequest {

 int? get expirySecs; int? get minAmountSats; String? get description; String? get issuer;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is CreateOfferRequest&&(identical(other.expirySecs, expirySecs) || other.expirySecs == expirySecs)&&(identical(other.minAmountSats, minAmountSats) || other.minAmountSats == minAmountSats)&&(identical(other.description, description) || other.description == description)&&(identical(other.issuer, issuer) || other.issuer == issuer));
}


@override
int get hashCode => Object.hash(runtimeType,expirySecs,minAmountSats,description,issuer);

@override
String toString() {
  return 'CreateOfferRequest(expirySecs: $expirySecs, minAmountSats: $minAmountSats, description: $description, issuer: $issuer)';
}


}





/// @nodoc


class _CreateOfferRequest implements CreateOfferRequest {
  const _CreateOfferRequest({this.expirySecs, this.minAmountSats, this.description, this.issuer});
  

@override final  int? expirySecs;
@override final  int? minAmountSats;
@override final  String? description;
@override final  String? issuer;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _CreateOfferRequest&&(identical(other.expirySecs, expirySecs) || other.expirySecs == expirySecs)&&(identical(other.minAmountSats, minAmountSats) || other.minAmountSats == minAmountSats)&&(identical(other.description, description) || other.description == description)&&(identical(other.issuer, issuer) || other.issuer == issuer));
}


@override
int get hashCode => Object.hash(runtimeType,expirySecs,minAmountSats,description,issuer);

@override
String toString() {
  return 'CreateOfferRequest(expirySecs: $expirySecs, minAmountSats: $minAmountSats, description: $description, issuer: $issuer)';
}


}




/// @nodoc
mixin _$CreateOfferResponse {

 Offer get offer;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is CreateOfferResponse&&(identical(other.offer, offer) || other.offer == offer));
}


@override
int get hashCode => Object.hash(runtimeType,offer);

@override
String toString() {
  return 'CreateOfferResponse(offer: $offer)';
}


}





/// @nodoc


class _CreateOfferResponse implements CreateOfferResponse {
  const _CreateOfferResponse({required this.offer});
  

@override final  Offer offer;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _CreateOfferResponse&&(identical(other.offer, offer) || other.offer == offer));
}


@override
int get hashCode => Object.hash(runtimeType,offer);

@override
String toString() {
  return 'CreateOfferResponse(offer: $offer)';
}


}




/// @nodoc
mixin _$FeeEstimate {

 int get amountSats;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is FeeEstimate&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats));
}


@override
int get hashCode => Object.hash(runtimeType,amountSats);

@override
String toString() {
  return 'FeeEstimate(amountSats: $amountSats)';
}


}





/// @nodoc


class _FeeEstimate implements FeeEstimate {
  const _FeeEstimate({required this.amountSats});
  

@override final  int amountSats;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _FeeEstimate&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats));
}


@override
int get hashCode => Object.hash(runtimeType,amountSats);

@override
String toString() {
  return 'FeeEstimate(amountSats: $amountSats)';
}


}




/// @nodoc
mixin _$FiatCurrency {

 String get code; String get name;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is FiatCurrency&&(identical(other.code, code) || other.code == code)&&(identical(other.name, name) || other.name == name));
}


@override
int get hashCode => Object.hash(runtimeType,code,name);

@override
String toString() {
  return 'FiatCurrency(code: $code, name: $name)';
}


}





/// @nodoc


class _FiatCurrency implements FiatCurrency {
  const _FiatCurrency({required this.code, required this.name});
  

@override final  String code;
@override final  String name;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _FiatCurrency&&(identical(other.code, code) || other.code == code)&&(identical(other.name, name) || other.name == name));
}


@override
int get hashCode => Object.hash(runtimeType,code,name);

@override
String toString() {
  return 'FiatCurrency(code: $code, name: $name)';
}


}




/// @nodoc
mixin _$FiatRate {

 String get fiat; double get rate;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is FiatRate&&(identical(other.fiat, fiat) || other.fiat == fiat)&&(identical(other.rate, rate) || other.rate == rate));
}


@override
int get hashCode => Object.hash(runtimeType,fiat,rate);

@override
String toString() {
  return 'FiatRate(fiat: $fiat, rate: $rate)';
}


}





/// @nodoc


class _FiatRate implements FiatRate {
  const _FiatRate({required this.fiat, required this.rate});
  

@override final  String fiat;
@override final  double rate;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _FiatRate&&(identical(other.fiat, fiat) || other.fiat == fiat)&&(identical(other.rate, rate) || other.rate == rate));
}


@override
int get hashCode => Object.hash(runtimeType,fiat,rate);

@override
String toString() {
  return 'FiatRate(fiat: $fiat, rate: $rate)';
}


}




/// @nodoc
mixin _$FiatRates {

 int get timestampMs; List<FiatRate> get rates;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is FiatRates&&(identical(other.timestampMs, timestampMs) || other.timestampMs == timestampMs)&&const DeepCollectionEquality().equals(other.rates, rates));
}


@override
int get hashCode => Object.hash(runtimeType,timestampMs,const DeepCollectionEquality().hash(rates));

@override
String toString() {
  return 'FiatRates(timestampMs: $timestampMs, rates: $rates)';
}


}





/// @nodoc


class _FiatRates extends FiatRates {
  const _FiatRates({required this.timestampMs, required final  List<FiatRate> rates}): _rates = rates,super._();
  

@override final  int timestampMs;
 final  List<FiatRate> _rates;
@override List<FiatRate> get rates {
  if (_rates is EqualUnmodifiableListView) return _rates;
  // ignore: implicit_dynamic_type
  return EqualUnmodifiableListView(_rates);
}





@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _FiatRates&&(identical(other.timestampMs, timestampMs) || other.timestampMs == timestampMs)&&const DeepCollectionEquality().equals(other._rates, _rates));
}


@override
int get hashCode => Object.hash(runtimeType,timestampMs,const DeepCollectionEquality().hash(_rates));

@override
String toString() {
  return 'FiatRates(timestampMs: $timestampMs, rates: $rates)';
}


}




/// @nodoc
mixin _$GetHumanBitcoinAddressResponse {

 String get humanBitcoinAddress; String get lightningAddress; Offer get offer; bool get updatable;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is GetHumanBitcoinAddressResponse&&(identical(other.humanBitcoinAddress, humanBitcoinAddress) || other.humanBitcoinAddress == humanBitcoinAddress)&&(identical(other.lightningAddress, lightningAddress) || other.lightningAddress == lightningAddress)&&(identical(other.offer, offer) || other.offer == offer)&&(identical(other.updatable, updatable) || other.updatable == updatable));
}


@override
int get hashCode => Object.hash(runtimeType,humanBitcoinAddress,lightningAddress,offer,updatable);

@override
String toString() {
  return 'GetHumanBitcoinAddressResponse(humanBitcoinAddress: $humanBitcoinAddress, lightningAddress: $lightningAddress, offer: $offer, updatable: $updatable)';
}


}





/// @nodoc


class _GetHumanBitcoinAddressResponse implements GetHumanBitcoinAddressResponse {
  const _GetHumanBitcoinAddressResponse({required this.humanBitcoinAddress, required this.lightningAddress, required this.offer, required this.updatable});
  

@override final  String humanBitcoinAddress;
@override final  String lightningAddress;
@override final  Offer offer;
@override final  bool updatable;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _GetHumanBitcoinAddressResponse&&(identical(other.humanBitcoinAddress, humanBitcoinAddress) || other.humanBitcoinAddress == humanBitcoinAddress)&&(identical(other.lightningAddress, lightningAddress) || other.lightningAddress == lightningAddress)&&(identical(other.offer, offer) || other.offer == offer)&&(identical(other.updatable, updatable) || other.updatable == updatable));
}


@override
int get hashCode => Object.hash(runtimeType,humanBitcoinAddress,lightningAddress,offer,updatable);

@override
String toString() {
  return 'GetHumanBitcoinAddressResponse(humanBitcoinAddress: $humanBitcoinAddress, lightningAddress: $lightningAddress, offer: $offer, updatable: $updatable)';
}


}




/// @nodoc
mixin _$ListChannelsResponse {

 List<LxChannelDetails> get channels;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is ListChannelsResponse&&const DeepCollectionEquality().equals(other.channels, channels));
}


@override
int get hashCode => Object.hash(runtimeType,const DeepCollectionEquality().hash(channels));

@override
String toString() {
  return 'ListChannelsResponse(channels: $channels)';
}


}





/// @nodoc


class _ListChannelsResponse implements ListChannelsResponse {
  const _ListChannelsResponse({required final  List<LxChannelDetails> channels}): _channels = channels;
  

 final  List<LxChannelDetails> _channels;
@override List<LxChannelDetails> get channels {
  if (_channels is EqualUnmodifiableListView) return _channels;
  // ignore: implicit_dynamic_type
  return EqualUnmodifiableListView(_channels);
}





@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _ListChannelsResponse&&const DeepCollectionEquality().equals(other._channels, _channels));
}


@override
int get hashCode => Object.hash(runtimeType,const DeepCollectionEquality().hash(_channels));

@override
String toString() {
  return 'ListChannelsResponse(channels: $channels)';
}


}




/// @nodoc
mixin _$NodeInfo {

 String get nodePk; String get version; String get measurement; Balance get balance;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is NodeInfo&&(identical(other.nodePk, nodePk) || other.nodePk == nodePk)&&(identical(other.version, version) || other.version == version)&&(identical(other.measurement, measurement) || other.measurement == measurement)&&(identical(other.balance, balance) || other.balance == balance));
}


@override
int get hashCode => Object.hash(runtimeType,nodePk,version,measurement,balance);

@override
String toString() {
  return 'NodeInfo(nodePk: $nodePk, version: $version, measurement: $measurement, balance: $balance)';
}


}





/// @nodoc


class _NodeInfo implements NodeInfo {
  const _NodeInfo({required this.nodePk, required this.version, required this.measurement, required this.balance});
  

@override final  String nodePk;
@override final  String version;
@override final  String measurement;
@override final  Balance balance;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _NodeInfo&&(identical(other.nodePk, nodePk) || other.nodePk == nodePk)&&(identical(other.version, version) || other.version == version)&&(identical(other.measurement, measurement) || other.measurement == measurement)&&(identical(other.balance, balance) || other.balance == balance));
}


@override
int get hashCode => Object.hash(runtimeType,nodePk,version,measurement,balance);

@override
String toString() {
  return 'NodeInfo(nodePk: $nodePk, version: $version, measurement: $measurement, balance: $balance)';
}


}




/// @nodoc
mixin _$OnchainDescriptors {

 String get multipathDescriptor; String get externalDescriptor; String get internalDescriptor; String get accountZpub;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is OnchainDescriptors&&(identical(other.multipathDescriptor, multipathDescriptor) || other.multipathDescriptor == multipathDescriptor)&&(identical(other.externalDescriptor, externalDescriptor) || other.externalDescriptor == externalDescriptor)&&(identical(other.internalDescriptor, internalDescriptor) || other.internalDescriptor == internalDescriptor)&&(identical(other.accountZpub, accountZpub) || other.accountZpub == accountZpub));
}


@override
int get hashCode => Object.hash(runtimeType,multipathDescriptor,externalDescriptor,internalDescriptor,accountZpub);

@override
String toString() {
  return 'OnchainDescriptors(multipathDescriptor: $multipathDescriptor, externalDescriptor: $externalDescriptor, internalDescriptor: $internalDescriptor, accountZpub: $accountZpub)';
}


}





/// @nodoc


class _OnchainDescriptors implements OnchainDescriptors {
  const _OnchainDescriptors({required this.multipathDescriptor, required this.externalDescriptor, required this.internalDescriptor, required this.accountZpub});
  

@override final  String multipathDescriptor;
@override final  String externalDescriptor;
@override final  String internalDescriptor;
@override final  String accountZpub;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _OnchainDescriptors&&(identical(other.multipathDescriptor, multipathDescriptor) || other.multipathDescriptor == multipathDescriptor)&&(identical(other.externalDescriptor, externalDescriptor) || other.externalDescriptor == externalDescriptor)&&(identical(other.internalDescriptor, internalDescriptor) || other.internalDescriptor == internalDescriptor)&&(identical(other.accountZpub, accountZpub) || other.accountZpub == accountZpub));
}


@override
int get hashCode => Object.hash(runtimeType,multipathDescriptor,externalDescriptor,internalDescriptor,accountZpub);

@override
String toString() {
  return 'OnchainDescriptors(multipathDescriptor: $multipathDescriptor, externalDescriptor: $externalDescriptor, internalDescriptor: $internalDescriptor, accountZpub: $accountZpub)';
}


}




/// @nodoc
mixin _$OnchainDescriptorsInfo {

 OnchainDescriptors get current; OnchainDescriptors? get legacy;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is OnchainDescriptorsInfo&&(identical(other.current, current) || other.current == current)&&(identical(other.legacy, legacy) || other.legacy == legacy));
}


@override
int get hashCode => Object.hash(runtimeType,current,legacy);

@override
String toString() {
  return 'OnchainDescriptorsInfo(current: $current, legacy: $legacy)';
}


}





/// @nodoc


class _OnchainDescriptorsInfo implements OnchainDescriptorsInfo {
  const _OnchainDescriptorsInfo({required this.current, this.legacy});
  

@override final  OnchainDescriptors current;
@override final  OnchainDescriptors? legacy;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _OnchainDescriptorsInfo&&(identical(other.current, current) || other.current == current)&&(identical(other.legacy, legacy) || other.legacy == legacy));
}


@override
int get hashCode => Object.hash(runtimeType,current,legacy);

@override
String toString() {
  return 'OnchainDescriptorsInfo(current: $current, legacy: $legacy)';
}


}




/// @nodoc
mixin _$OpenChannelPreflightRequest {

 int get valueSats;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is OpenChannelPreflightRequest&&(identical(other.valueSats, valueSats) || other.valueSats == valueSats));
}


@override
int get hashCode => Object.hash(runtimeType,valueSats);

@override
String toString() {
  return 'OpenChannelPreflightRequest(valueSats: $valueSats)';
}


}





/// @nodoc


class _OpenChannelPreflightRequest implements OpenChannelPreflightRequest {
  const _OpenChannelPreflightRequest({required this.valueSats});
  

@override final  int valueSats;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _OpenChannelPreflightRequest&&(identical(other.valueSats, valueSats) || other.valueSats == valueSats));
}


@override
int get hashCode => Object.hash(runtimeType,valueSats);

@override
String toString() {
  return 'OpenChannelPreflightRequest(valueSats: $valueSats)';
}


}




/// @nodoc
mixin _$OpenChannelPreflightResponse {

 int get feeEstimateSats;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is OpenChannelPreflightResponse&&(identical(other.feeEstimateSats, feeEstimateSats) || other.feeEstimateSats == feeEstimateSats));
}


@override
int get hashCode => Object.hash(runtimeType,feeEstimateSats);

@override
String toString() {
  return 'OpenChannelPreflightResponse(feeEstimateSats: $feeEstimateSats)';
}


}





/// @nodoc


class _OpenChannelPreflightResponse implements OpenChannelPreflightResponse {
  const _OpenChannelPreflightResponse({required this.feeEstimateSats});
  

@override final  int feeEstimateSats;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _OpenChannelPreflightResponse&&(identical(other.feeEstimateSats, feeEstimateSats) || other.feeEstimateSats == feeEstimateSats));
}


@override
int get hashCode => Object.hash(runtimeType,feeEstimateSats);

@override
String toString() {
  return 'OpenChannelPreflightResponse(feeEstimateSats: $feeEstimateSats)';
}


}




/// @nodoc
mixin _$OpenChannelRequest {

 UserChannelId get userChannelId; int get valueSats;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is OpenChannelRequest&&(identical(other.userChannelId, userChannelId) || other.userChannelId == userChannelId)&&(identical(other.valueSats, valueSats) || other.valueSats == valueSats));
}


@override
int get hashCode => Object.hash(runtimeType,userChannelId,valueSats);

@override
String toString() {
  return 'OpenChannelRequest(userChannelId: $userChannelId, valueSats: $valueSats)';
}


}





/// @nodoc


class _OpenChannelRequest implements OpenChannelRequest {
  const _OpenChannelRequest({required this.userChannelId, required this.valueSats});
  

@override final  UserChannelId userChannelId;
@override final  int valueSats;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _OpenChannelRequest&&(identical(other.userChannelId, userChannelId) || other.userChannelId == userChannelId)&&(identical(other.valueSats, valueSats) || other.valueSats == valueSats));
}


@override
int get hashCode => Object.hash(runtimeType,userChannelId,valueSats);

@override
String toString() {
  return 'OpenChannelRequest(userChannelId: $userChannelId, valueSats: $valueSats)';
}


}




/// @nodoc
mixin _$OpenChannelResponse {

 String get channelId;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is OpenChannelResponse&&(identical(other.channelId, channelId) || other.channelId == channelId));
}


@override
int get hashCode => Object.hash(runtimeType,channelId);

@override
String toString() {
  return 'OpenChannelResponse(channelId: $channelId)';
}


}





/// @nodoc


class _OpenChannelResponse implements OpenChannelResponse {
  const _OpenChannelResponse({required this.channelId});
  

@override final  String channelId;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _OpenChannelResponse&&(identical(other.channelId, channelId) || other.channelId == channelId));
}


@override
int get hashCode => Object.hash(runtimeType,channelId);

@override
String toString() {
  return 'OpenChannelResponse(channelId: $channelId)';
}


}




/// @nodoc
mixin _$PayInvoicePreflightRequest {

 String get invoice; int? get fallbackAmountSats; PaymentKind get kind;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayInvoicePreflightRequest&&(identical(other.invoice, invoice) || other.invoice == invoice)&&(identical(other.fallbackAmountSats, fallbackAmountSats) || other.fallbackAmountSats == fallbackAmountSats)&&(identical(other.kind, kind) || other.kind == kind));
}


@override
int get hashCode => Object.hash(runtimeType,invoice,fallbackAmountSats,kind);

@override
String toString() {
  return 'PayInvoicePreflightRequest(invoice: $invoice, fallbackAmountSats: $fallbackAmountSats, kind: $kind)';
}


}





/// @nodoc


class _PayInvoicePreflightRequest implements PayInvoicePreflightRequest {
  const _PayInvoicePreflightRequest({required this.invoice, this.fallbackAmountSats, required this.kind});
  

@override final  String invoice;
@override final  int? fallbackAmountSats;
@override final  PaymentKind kind;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayInvoicePreflightRequest&&(identical(other.invoice, invoice) || other.invoice == invoice)&&(identical(other.fallbackAmountSats, fallbackAmountSats) || other.fallbackAmountSats == fallbackAmountSats)&&(identical(other.kind, kind) || other.kind == kind));
}


@override
int get hashCode => Object.hash(runtimeType,invoice,fallbackAmountSats,kind);

@override
String toString() {
  return 'PayInvoicePreflightRequest(invoice: $invoice, fallbackAmountSats: $fallbackAmountSats, kind: $kind)';
}


}




/// @nodoc
mixin _$PayInvoicePreflightResponse {

 int get amountSats; int get feesSats; Uint8List get ldkRoute;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayInvoicePreflightResponse&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.feesSats, feesSats) || other.feesSats == feesSats)&&const DeepCollectionEquality().equals(other.ldkRoute, ldkRoute));
}


@override
int get hashCode => Object.hash(runtimeType,amountSats,feesSats,const DeepCollectionEquality().hash(ldkRoute));

@override
String toString() {
  return 'PayInvoicePreflightResponse(amountSats: $amountSats, feesSats: $feesSats, ldkRoute: $ldkRoute)';
}


}





/// @nodoc


class _PayInvoicePreflightResponse implements PayInvoicePreflightResponse {
  const _PayInvoicePreflightResponse({required this.amountSats, required this.feesSats, required this.ldkRoute});
  

@override final  int amountSats;
@override final  int feesSats;
@override final  Uint8List ldkRoute;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayInvoicePreflightResponse&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.feesSats, feesSats) || other.feesSats == feesSats)&&const DeepCollectionEquality().equals(other.ldkRoute, ldkRoute));
}


@override
int get hashCode => Object.hash(runtimeType,amountSats,feesSats,const DeepCollectionEquality().hash(ldkRoute));

@override
String toString() {
  return 'PayInvoicePreflightResponse(amountSats: $amountSats, feesSats: $feesSats, ldkRoute: $ldkRoute)';
}


}




/// @nodoc
mixin _$PayInvoiceRequest {

 String get invoice; int? get fallbackAmountSats; String? get lud12Comment; String? get personalNote; PaymentKind get kind; Uint8List? get ldkRoute;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayInvoiceRequest&&(identical(other.invoice, invoice) || other.invoice == invoice)&&(identical(other.fallbackAmountSats, fallbackAmountSats) || other.fallbackAmountSats == fallbackAmountSats)&&(identical(other.lud12Comment, lud12Comment) || other.lud12Comment == lud12Comment)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote)&&(identical(other.kind, kind) || other.kind == kind)&&const DeepCollectionEquality().equals(other.ldkRoute, ldkRoute));
}


@override
int get hashCode => Object.hash(runtimeType,invoice,fallbackAmountSats,lud12Comment,personalNote,kind,const DeepCollectionEquality().hash(ldkRoute));

@override
String toString() {
  return 'PayInvoiceRequest(invoice: $invoice, fallbackAmountSats: $fallbackAmountSats, lud12Comment: $lud12Comment, personalNote: $personalNote, kind: $kind, ldkRoute: $ldkRoute)';
}


}





/// @nodoc


class _PayInvoiceRequest implements PayInvoiceRequest {
  const _PayInvoiceRequest({required this.invoice, this.fallbackAmountSats, this.lud12Comment, this.personalNote, required this.kind, this.ldkRoute});
  

@override final  String invoice;
@override final  int? fallbackAmountSats;
@override final  String? lud12Comment;
@override final  String? personalNote;
@override final  PaymentKind kind;
@override final  Uint8List? ldkRoute;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayInvoiceRequest&&(identical(other.invoice, invoice) || other.invoice == invoice)&&(identical(other.fallbackAmountSats, fallbackAmountSats) || other.fallbackAmountSats == fallbackAmountSats)&&(identical(other.lud12Comment, lud12Comment) || other.lud12Comment == lud12Comment)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote)&&(identical(other.kind, kind) || other.kind == kind)&&const DeepCollectionEquality().equals(other.ldkRoute, ldkRoute));
}


@override
int get hashCode => Object.hash(runtimeType,invoice,fallbackAmountSats,lud12Comment,personalNote,kind,const DeepCollectionEquality().hash(ldkRoute));

@override
String toString() {
  return 'PayInvoiceRequest(invoice: $invoice, fallbackAmountSats: $fallbackAmountSats, lud12Comment: $lud12Comment, personalNote: $personalNote, kind: $kind, ldkRoute: $ldkRoute)';
}


}




/// @nodoc
mixin _$PayInvoiceResponse {

 PaymentCreatedIndex get index;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayInvoiceResponse&&(identical(other.index, index) || other.index == index));
}


@override
int get hashCode => Object.hash(runtimeType,index);

@override
String toString() {
  return 'PayInvoiceResponse(index: $index)';
}


}





/// @nodoc


class _PayInvoiceResponse implements PayInvoiceResponse {
  const _PayInvoiceResponse({required this.index});
  

@override final  PaymentCreatedIndex index;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayInvoiceResponse&&(identical(other.index, index) || other.index == index));
}


@override
int get hashCode => Object.hash(runtimeType,index);

@override
String toString() {
  return 'PayInvoiceResponse(index: $index)';
}


}




/// @nodoc
mixin _$PayOfferPreflightRequest {

 ClientPaymentId get clientPaymentId; String get offer; int get amountSats; String? get payerNote;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayOfferPreflightRequest&&(identical(other.clientPaymentId, clientPaymentId) || other.clientPaymentId == clientPaymentId)&&(identical(other.offer, offer) || other.offer == offer)&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.payerNote, payerNote) || other.payerNote == payerNote));
}


@override
int get hashCode => Object.hash(runtimeType,clientPaymentId,offer,amountSats,payerNote);

@override
String toString() {
  return 'PayOfferPreflightRequest(clientPaymentId: $clientPaymentId, offer: $offer, amountSats: $amountSats, payerNote: $payerNote)';
}


}





/// @nodoc


class _PayOfferPreflightRequest implements PayOfferPreflightRequest {
  const _PayOfferPreflightRequest({required this.clientPaymentId, required this.offer, required this.amountSats, this.payerNote});
  

@override final  ClientPaymentId clientPaymentId;
@override final  String offer;
@override final  int amountSats;
@override final  String? payerNote;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayOfferPreflightRequest&&(identical(other.clientPaymentId, clientPaymentId) || other.clientPaymentId == clientPaymentId)&&(identical(other.offer, offer) || other.offer == offer)&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.payerNote, payerNote) || other.payerNote == payerNote));
}


@override
int get hashCode => Object.hash(runtimeType,clientPaymentId,offer,amountSats,payerNote);

@override
String toString() {
  return 'PayOfferPreflightRequest(clientPaymentId: $clientPaymentId, offer: $offer, amountSats: $amountSats, payerNote: $payerNote)';
}


}




/// @nodoc
mixin _$PayOfferPreflightResponse {

 int get amountSats; int get feesSats; Uint8List get invoice; Uint8List get ldkRoute;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayOfferPreflightResponse&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.feesSats, feesSats) || other.feesSats == feesSats)&&const DeepCollectionEquality().equals(other.invoice, invoice)&&const DeepCollectionEquality().equals(other.ldkRoute, ldkRoute));
}


@override
int get hashCode => Object.hash(runtimeType,amountSats,feesSats,const DeepCollectionEquality().hash(invoice),const DeepCollectionEquality().hash(ldkRoute));

@override
String toString() {
  return 'PayOfferPreflightResponse(amountSats: $amountSats, feesSats: $feesSats, invoice: $invoice, ldkRoute: $ldkRoute)';
}


}





/// @nodoc


class _PayOfferPreflightResponse implements PayOfferPreflightResponse {
  const _PayOfferPreflightResponse({required this.amountSats, required this.feesSats, required this.invoice, required this.ldkRoute});
  

@override final  int amountSats;
@override final  int feesSats;
@override final  Uint8List invoice;
@override final  Uint8List ldkRoute;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayOfferPreflightResponse&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.feesSats, feesSats) || other.feesSats == feesSats)&&const DeepCollectionEquality().equals(other.invoice, invoice)&&const DeepCollectionEquality().equals(other.ldkRoute, ldkRoute));
}


@override
int get hashCode => Object.hash(runtimeType,amountSats,feesSats,const DeepCollectionEquality().hash(invoice),const DeepCollectionEquality().hash(ldkRoute));

@override
String toString() {
  return 'PayOfferPreflightResponse(amountSats: $amountSats, feesSats: $feesSats, invoice: $invoice, ldkRoute: $ldkRoute)';
}


}




/// @nodoc
mixin _$PayOfferRequest {

 ClientPaymentId get clientPaymentId; String get offer; int get amountSats; String? get payerNote; String? get personalNote; PaymentKind get kind; Uint8List? get invoice; Uint8List? get ldkRoute;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayOfferRequest&&(identical(other.clientPaymentId, clientPaymentId) || other.clientPaymentId == clientPaymentId)&&(identical(other.offer, offer) || other.offer == offer)&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.payerNote, payerNote) || other.payerNote == payerNote)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote)&&(identical(other.kind, kind) || other.kind == kind)&&const DeepCollectionEquality().equals(other.invoice, invoice)&&const DeepCollectionEquality().equals(other.ldkRoute, ldkRoute));
}


@override
int get hashCode => Object.hash(runtimeType,clientPaymentId,offer,amountSats,payerNote,personalNote,kind,const DeepCollectionEquality().hash(invoice),const DeepCollectionEquality().hash(ldkRoute));

@override
String toString() {
  return 'PayOfferRequest(clientPaymentId: $clientPaymentId, offer: $offer, amountSats: $amountSats, payerNote: $payerNote, personalNote: $personalNote, kind: $kind, invoice: $invoice, ldkRoute: $ldkRoute)';
}


}





/// @nodoc


class _PayOfferRequest implements PayOfferRequest {
  const _PayOfferRequest({required this.clientPaymentId, required this.offer, required this.amountSats, this.payerNote, this.personalNote, required this.kind, this.invoice, this.ldkRoute});
  

@override final  ClientPaymentId clientPaymentId;
@override final  String offer;
@override final  int amountSats;
@override final  String? payerNote;
@override final  String? personalNote;
@override final  PaymentKind kind;
@override final  Uint8List? invoice;
@override final  Uint8List? ldkRoute;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayOfferRequest&&(identical(other.clientPaymentId, clientPaymentId) || other.clientPaymentId == clientPaymentId)&&(identical(other.offer, offer) || other.offer == offer)&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.payerNote, payerNote) || other.payerNote == payerNote)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote)&&(identical(other.kind, kind) || other.kind == kind)&&const DeepCollectionEquality().equals(other.invoice, invoice)&&const DeepCollectionEquality().equals(other.ldkRoute, ldkRoute));
}


@override
int get hashCode => Object.hash(runtimeType,clientPaymentId,offer,amountSats,payerNote,personalNote,kind,const DeepCollectionEquality().hash(invoice),const DeepCollectionEquality().hash(ldkRoute));

@override
String toString() {
  return 'PayOfferRequest(clientPaymentId: $clientPaymentId, offer: $offer, amountSats: $amountSats, payerNote: $payerNote, personalNote: $personalNote, kind: $kind, invoice: $invoice, ldkRoute: $ldkRoute)';
}


}




/// @nodoc
mixin _$PayOfferResponse {

 PaymentCreatedIndex get index;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayOfferResponse&&(identical(other.index, index) || other.index == index));
}


@override
int get hashCode => Object.hash(runtimeType,index);

@override
String toString() {
  return 'PayOfferResponse(index: $index)';
}


}





/// @nodoc


class _PayOfferResponse implements PayOfferResponse {
  const _PayOfferResponse({required this.index});
  

@override final  PaymentCreatedIndex index;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayOfferResponse&&(identical(other.index, index) || other.index == index));
}


@override
int get hashCode => Object.hash(runtimeType,index);

@override
String toString() {
  return 'PayOfferResponse(index: $index)';
}


}




/// @nodoc
mixin _$PayOnchainPreflightRequest {

 ClientPaymentId get clientPaymentId; String get address; int get amountSats;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayOnchainPreflightRequest&&(identical(other.clientPaymentId, clientPaymentId) || other.clientPaymentId == clientPaymentId)&&(identical(other.address, address) || other.address == address)&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats));
}


@override
int get hashCode => Object.hash(runtimeType,clientPaymentId,address,amountSats);

@override
String toString() {
  return 'PayOnchainPreflightRequest(clientPaymentId: $clientPaymentId, address: $address, amountSats: $amountSats)';
}


}





/// @nodoc


class _PayOnchainPreflightRequest implements PayOnchainPreflightRequest {
  const _PayOnchainPreflightRequest({required this.clientPaymentId, required this.address, required this.amountSats});
  

@override final  ClientPaymentId clientPaymentId;
@override final  String address;
@override final  int amountSats;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayOnchainPreflightRequest&&(identical(other.clientPaymentId, clientPaymentId) || other.clientPaymentId == clientPaymentId)&&(identical(other.address, address) || other.address == address)&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats));
}


@override
int get hashCode => Object.hash(runtimeType,clientPaymentId,address,amountSats);

@override
String toString() {
  return 'PayOnchainPreflightRequest(clientPaymentId: $clientPaymentId, address: $address, amountSats: $amountSats)';
}


}




/// @nodoc
mixin _$PayOnchainPreflightResponse {

 FeeEstimate? get high; FeeEstimate get normal; FeeEstimate get background;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayOnchainPreflightResponse&&(identical(other.high, high) || other.high == high)&&(identical(other.normal, normal) || other.normal == normal)&&(identical(other.background, background) || other.background == background));
}


@override
int get hashCode => Object.hash(runtimeType,high,normal,background);

@override
String toString() {
  return 'PayOnchainPreflightResponse(high: $high, normal: $normal, background: $background)';
}


}





/// @nodoc


class _PayOnchainPreflightResponse implements PayOnchainPreflightResponse {
  const _PayOnchainPreflightResponse({this.high, required this.normal, required this.background});
  

@override final  FeeEstimate? high;
@override final  FeeEstimate normal;
@override final  FeeEstimate background;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayOnchainPreflightResponse&&(identical(other.high, high) || other.high == high)&&(identical(other.normal, normal) || other.normal == normal)&&(identical(other.background, background) || other.background == background));
}


@override
int get hashCode => Object.hash(runtimeType,high,normal,background);

@override
String toString() {
  return 'PayOnchainPreflightResponse(high: $high, normal: $normal, background: $background)';
}


}




/// @nodoc
mixin _$PayOnchainRequest {

 ClientPaymentId get clientPaymentId; String get address; int get amountSats; ConfirmationPriority get priority; String? get personalNote;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayOnchainRequest&&(identical(other.clientPaymentId, clientPaymentId) || other.clientPaymentId == clientPaymentId)&&(identical(other.address, address) || other.address == address)&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.priority, priority) || other.priority == priority)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote));
}


@override
int get hashCode => Object.hash(runtimeType,clientPaymentId,address,amountSats,priority,personalNote);

@override
String toString() {
  return 'PayOnchainRequest(clientPaymentId: $clientPaymentId, address: $address, amountSats: $amountSats, priority: $priority, personalNote: $personalNote)';
}


}





/// @nodoc


class _PayOnchainRequest implements PayOnchainRequest {
  const _PayOnchainRequest({required this.clientPaymentId, required this.address, required this.amountSats, required this.priority, this.personalNote});
  

@override final  ClientPaymentId clientPaymentId;
@override final  String address;
@override final  int amountSats;
@override final  ConfirmationPriority priority;
@override final  String? personalNote;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayOnchainRequest&&(identical(other.clientPaymentId, clientPaymentId) || other.clientPaymentId == clientPaymentId)&&(identical(other.address, address) || other.address == address)&&(identical(other.amountSats, amountSats) || other.amountSats == amountSats)&&(identical(other.priority, priority) || other.priority == priority)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote));
}


@override
int get hashCode => Object.hash(runtimeType,clientPaymentId,address,amountSats,priority,personalNote);

@override
String toString() {
  return 'PayOnchainRequest(clientPaymentId: $clientPaymentId, address: $address, amountSats: $amountSats, priority: $priority, personalNote: $personalNote)';
}


}




/// @nodoc
mixin _$PayOnchainResponse {

 PaymentCreatedIndex get index;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PayOnchainResponse&&(identical(other.index, index) || other.index == index));
}


@override
int get hashCode => Object.hash(runtimeType,index);

@override
String toString() {
  return 'PayOnchainResponse(index: $index)';
}


}





/// @nodoc


class _PayOnchainResponse implements PayOnchainResponse {
  const _PayOnchainResponse({required this.index});
  

@override final  PaymentCreatedIndex index;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PayOnchainResponse&&(identical(other.index, index) || other.index == index));
}


@override
int get hashCode => Object.hash(runtimeType,index);

@override
String toString() {
  return 'PayOnchainResponse(index: $index)';
}


}




/// @nodoc
mixin _$PaymentSyncSummary {

 PaymentUpdatedIndex? get latestUpdatedIndex; int get numNew; int get numUpdated;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is PaymentSyncSummary&&(identical(other.latestUpdatedIndex, latestUpdatedIndex) || other.latestUpdatedIndex == latestUpdatedIndex)&&(identical(other.numNew, numNew) || other.numNew == numNew)&&(identical(other.numUpdated, numUpdated) || other.numUpdated == numUpdated));
}


@override
int get hashCode => Object.hash(runtimeType,latestUpdatedIndex,numNew,numUpdated);

@override
String toString() {
  return 'PaymentSyncSummary(latestUpdatedIndex: $latestUpdatedIndex, numNew: $numNew, numUpdated: $numUpdated)';
}


}





/// @nodoc


class _PaymentSyncSummary implements PaymentSyncSummary {
  const _PaymentSyncSummary({this.latestUpdatedIndex, required this.numNew, required this.numUpdated});
  

@override final  PaymentUpdatedIndex? latestUpdatedIndex;
@override final  int numNew;
@override final  int numUpdated;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _PaymentSyncSummary&&(identical(other.latestUpdatedIndex, latestUpdatedIndex) || other.latestUpdatedIndex == latestUpdatedIndex)&&(identical(other.numNew, numNew) || other.numNew == numNew)&&(identical(other.numUpdated, numUpdated) || other.numUpdated == numUpdated));
}


@override
int get hashCode => Object.hash(runtimeType,latestUpdatedIndex,numNew,numUpdated);

@override
String toString() {
  return 'PaymentSyncSummary(latestUpdatedIndex: $latestUpdatedIndex, numNew: $numNew, numUpdated: $numUpdated)';
}


}




/// @nodoc
mixin _$RevokeClientRequest {

 String get pubkey;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is RevokeClientRequest&&(identical(other.pubkey, pubkey) || other.pubkey == pubkey));
}


@override
int get hashCode => Object.hash(runtimeType,pubkey);

@override
String toString() {
  return 'RevokeClientRequest(pubkey: $pubkey)';
}


}





/// @nodoc


class _RevokeClientRequest implements RevokeClientRequest {
  const _RevokeClientRequest({required this.pubkey});
  

@override final  String pubkey;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _RevokeClientRequest&&(identical(other.pubkey, pubkey) || other.pubkey == pubkey));
}


@override
int get hashCode => Object.hash(runtimeType,pubkey);

@override
String toString() {
  return 'RevokeClientRequest(pubkey: $pubkey)';
}


}




/// @nodoc
mixin _$UpdatePersonalNote {

 PaymentCreatedIndex get index; String? get personalNote;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is UpdatePersonalNote&&(identical(other.index, index) || other.index == index)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote));
}


@override
int get hashCode => Object.hash(runtimeType,index,personalNote);

@override
String toString() {
  return 'UpdatePersonalNote(index: $index, personalNote: $personalNote)';
}


}





/// @nodoc


class _UpdatePersonalNote implements UpdatePersonalNote {
  const _UpdatePersonalNote({required this.index, this.personalNote});
  

@override final  PaymentCreatedIndex index;
@override final  String? personalNote;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _UpdatePersonalNote&&(identical(other.index, index) || other.index == index)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote));
}


@override
int get hashCode => Object.hash(runtimeType,index,personalNote);

@override
String toString() {
  return 'UpdatePersonalNote(index: $index, personalNote: $personalNote)';
}


}




/// @nodoc
mixin _$UpdateUserSettingsRequest {

 String? get autoWithdrawAddress; bool? get autoWithdrawPaused; int? get autoWithdrawThresholdSats; String? get preferredFiatCurrency;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is UpdateUserSettingsRequest&&(identical(other.autoWithdrawAddress, autoWithdrawAddress) || other.autoWithdrawAddress == autoWithdrawAddress)&&(identical(other.autoWithdrawPaused, autoWithdrawPaused) || other.autoWithdrawPaused == autoWithdrawPaused)&&(identical(other.autoWithdrawThresholdSats, autoWithdrawThresholdSats) || other.autoWithdrawThresholdSats == autoWithdrawThresholdSats)&&(identical(other.preferredFiatCurrency, preferredFiatCurrency) || other.preferredFiatCurrency == preferredFiatCurrency));
}


@override
int get hashCode => Object.hash(runtimeType,autoWithdrawAddress,autoWithdrawPaused,autoWithdrawThresholdSats,preferredFiatCurrency);

@override
String toString() {
  return 'UpdateUserSettingsRequest(autoWithdrawAddress: $autoWithdrawAddress, autoWithdrawPaused: $autoWithdrawPaused, autoWithdrawThresholdSats: $autoWithdrawThresholdSats, preferredFiatCurrency: $preferredFiatCurrency)';
}


}





/// @nodoc


class _UpdateUserSettingsRequest implements UpdateUserSettingsRequest {
  const _UpdateUserSettingsRequest({this.autoWithdrawAddress, this.autoWithdrawPaused, this.autoWithdrawThresholdSats, this.preferredFiatCurrency});
  

@override final  String? autoWithdrawAddress;
@override final  bool? autoWithdrawPaused;
@override final  int? autoWithdrawThresholdSats;
@override final  String? preferredFiatCurrency;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _UpdateUserSettingsRequest&&(identical(other.autoWithdrawAddress, autoWithdrawAddress) || other.autoWithdrawAddress == autoWithdrawAddress)&&(identical(other.autoWithdrawPaused, autoWithdrawPaused) || other.autoWithdrawPaused == autoWithdrawPaused)&&(identical(other.autoWithdrawThresholdSats, autoWithdrawThresholdSats) || other.autoWithdrawThresholdSats == autoWithdrawThresholdSats)&&(identical(other.preferredFiatCurrency, preferredFiatCurrency) || other.preferredFiatCurrency == preferredFiatCurrency));
}


@override
int get hashCode => Object.hash(runtimeType,autoWithdrawAddress,autoWithdrawPaused,autoWithdrawThresholdSats,preferredFiatCurrency);

@override
String toString() {
  return 'UpdateUserSettingsRequest(autoWithdrawAddress: $autoWithdrawAddress, autoWithdrawPaused: $autoWithdrawPaused, autoWithdrawThresholdSats: $autoWithdrawThresholdSats, preferredFiatCurrency: $preferredFiatCurrency)';
}


}




/// @nodoc
mixin _$UserSettings {

 String? get autoWithdrawAddress; bool get autoWithdrawPaused; int? get autoWithdrawThresholdSats; String? get preferredFiatCurrency;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is UserSettings&&(identical(other.autoWithdrawAddress, autoWithdrawAddress) || other.autoWithdrawAddress == autoWithdrawAddress)&&(identical(other.autoWithdrawPaused, autoWithdrawPaused) || other.autoWithdrawPaused == autoWithdrawPaused)&&(identical(other.autoWithdrawThresholdSats, autoWithdrawThresholdSats) || other.autoWithdrawThresholdSats == autoWithdrawThresholdSats)&&(identical(other.preferredFiatCurrency, preferredFiatCurrency) || other.preferredFiatCurrency == preferredFiatCurrency));
}


@override
int get hashCode => Object.hash(runtimeType,autoWithdrawAddress,autoWithdrawPaused,autoWithdrawThresholdSats,preferredFiatCurrency);

@override
String toString() {
  return 'UserSettings(autoWithdrawAddress: $autoWithdrawAddress, autoWithdrawPaused: $autoWithdrawPaused, autoWithdrawThresholdSats: $autoWithdrawThresholdSats, preferredFiatCurrency: $preferredFiatCurrency)';
}


}





/// @nodoc


class _UserSettings extends UserSettings {
  const _UserSettings({this.autoWithdrawAddress, required this.autoWithdrawPaused, this.autoWithdrawThresholdSats, this.preferredFiatCurrency}): super._();
  

@override final  String? autoWithdrawAddress;
@override final  bool autoWithdrawPaused;
@override final  int? autoWithdrawThresholdSats;
@override final  String? preferredFiatCurrency;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _UserSettings&&(identical(other.autoWithdrawAddress, autoWithdrawAddress) || other.autoWithdrawAddress == autoWithdrawAddress)&&(identical(other.autoWithdrawPaused, autoWithdrawPaused) || other.autoWithdrawPaused == autoWithdrawPaused)&&(identical(other.autoWithdrawThresholdSats, autoWithdrawThresholdSats) || other.autoWithdrawThresholdSats == autoWithdrawThresholdSats)&&(identical(other.preferredFiatCurrency, preferredFiatCurrency) || other.preferredFiatCurrency == preferredFiatCurrency));
}


@override
int get hashCode => Object.hash(runtimeType,autoWithdrawAddress,autoWithdrawPaused,autoWithdrawThresholdSats,preferredFiatCurrency);

@override
String toString() {
  return 'UserSettings(autoWithdrawAddress: $autoWithdrawAddress, autoWithdrawPaused: $autoWithdrawPaused, autoWithdrawThresholdSats: $autoWithdrawThresholdSats, preferredFiatCurrency: $preferredFiatCurrency)';
}


}




/// @nodoc
mixin _$WithdrawLnurlRequest {

 LnurlWithdrawRequest get withdrawRequest; int get amountMsat; String? get description; String? get personalNote;



@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is WithdrawLnurlRequest&&(identical(other.withdrawRequest, withdrawRequest) || other.withdrawRequest == withdrawRequest)&&(identical(other.amountMsat, amountMsat) || other.amountMsat == amountMsat)&&(identical(other.description, description) || other.description == description)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote));
}


@override
int get hashCode => Object.hash(runtimeType,withdrawRequest,amountMsat,description,personalNote);

@override
String toString() {
  return 'WithdrawLnurlRequest(withdrawRequest: $withdrawRequest, amountMsat: $amountMsat, description: $description, personalNote: $personalNote)';
}


}





/// @nodoc


class _WithdrawLnurlRequest implements WithdrawLnurlRequest {
  const _WithdrawLnurlRequest({required this.withdrawRequest, required this.amountMsat, this.description, this.personalNote});
  

@override final  LnurlWithdrawRequest withdrawRequest;
@override final  int amountMsat;
@override final  String? description;
@override final  String? personalNote;




@override
bool operator ==(Object other) {
  return identical(this, other) || (other.runtimeType == runtimeType&&other is _WithdrawLnurlRequest&&(identical(other.withdrawRequest, withdrawRequest) || other.withdrawRequest == withdrawRequest)&&(identical(other.amountMsat, amountMsat) || other.amountMsat == amountMsat)&&(identical(other.description, description) || other.description == description)&&(identical(other.personalNote, personalNote) || other.personalNote == personalNote));
}


@override
int get hashCode => Object.hash(runtimeType,withdrawRequest,amountMsat,description,personalNote);

@override
String toString() {
  return 'WithdrawLnurlRequest(withdrawRequest: $withdrawRequest, amountMsat: $amountMsat, description: $description, personalNote: $personalNote)';
}


}




// dart format on
