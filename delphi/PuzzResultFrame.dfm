object PuzzelResultFrame: TPuzzelResultFrame
  Left = 0
  Top = 0
  Width = 443
  Height = 41
  Align = alTop
  TabOrder = 0
  object ResultBtn: TSpeedButton
    Left = 0
    Top = 0
    Width = 100
    Height = 25
    Hint = 'Add a new piece to the puzzel'
    AllowAllUp = True
    GroupIndex = 1
    Down = True
    Caption = 'What may be filled'
    Flat = True
    Layout = blGlyphTop
    ParentShowHint = False
    ShowHint = True
    OnClick = UpdateVCLAction
  end
  object EdgeBtn: TSpeedButton
    Left = 104
    Top = 0
    Width = 100
    Height = 25
    Hint = 'Copy the currently selected piece to a new one'
    AllowAllUp = True
    GroupIndex = 1
    Caption = 'What must be filled'
    Flat = True
    Layout = blGlyphTop
    ParentShowHint = False
    ShowHint = True
    OnClick = UpdateVCLAction
  end
end
