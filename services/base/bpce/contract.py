"""What a BPCE sidecar answers, field for field what the backend reads (connectors/bpce).

Every figure is a decimal string. Routes answer with `response_model_exclude_unset=True`, so a field
the reader left out stays out and one it set to None stays null.
"""

from pydantic import BaseModel, ConfigDict, Field

from picsou_sidecar.renewal import RenewalOnly


class _Answer(BaseModel):
    # A field these models do not know is refused, never dropped in silence.
    model_config = ConfigDict(extra="forbid")


class Keypad(_Answer):
    images: list[str] = Field(repr=False)
    columns: int


class InitiateResponse(_Answer):
    processId: str = Field(repr=False)
    keypad: Keypad
    expiresInSeconds: int


class KeypadResponse(_Answer):
    processId: str = Field(repr=False)
    status: str


class SessionResponse(_Answer):
    sessionState: str = Field(repr=False)


class TransactionPayload(_Answer):
    externalId: str
    date: str
    dueDate: str
    amount: str
    currency: str
    label: str
    typeCode: str | None


class LoanPayload(_Answer):
    borrowedAmount: str
    interestRate: str
    monthlyPayment: str
    insuranceMonthly: str | None
    signatureDate: str
    firstDueDate: str
    lastDueDate: str
    durationMonths: int
    linkedIban: str | None


class PerPositionPayload(_Answer):
    isin: str
    name: str
    priceDate: str
    compartmentId: int
    quantity: str
    unitPrice: str
    value: str


class PerPayload(_Answer):
    balance: str
    euroFundBalance: str
    valuationDate: str
    positions: list[PerPositionPayload]


class AccountPayload(_Answer):
    externalId: str
    kind: str
    name: str | None
    balance: str
    currency: str
    iban: str | None
    ibanAmbiguous: bool
    authorizedOverdraft: str | None
    ceiling: str | None
    remainingDepositCapacity: str | None
    fillingRatio: str | None
    cardNature: str | None
    parentExternalId: str | None
    nextDueDate: str | None
    transactions: list[TransactionPayload]
    snapshotComplete: bool
    loan: LoanPayload | None
    # Only on an insurer contract whose detail was read.
    per: PerPayload | None = None


class UnsupportedPayload(_Answer):
    externalId: str
    familyCode: str
    subFamilyCode: str | None


class UnavailablePayload(_Answer):
    externalId: str
    kind: str
    code: str


class SnapshotPayload(_Answer):
    accounts: list[AccountPayload]
    unsupported: list[UnsupportedPayload]
    unavailable: list[UnavailablePayload]
    # Only when the read rotated the session's cookies.
    sessionState: str | None = Field(default=None, repr=False)


AccountsResponse = SnapshotPayload | RenewalOnly
