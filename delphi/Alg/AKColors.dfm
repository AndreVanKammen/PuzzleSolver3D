object ColorFrame: TColorFrame
  Left = 0
  Top = 0
  Width = 210
  Height = 74
  TabOrder = 0
  object ColorButtonRandom: TSpeedButton
    Left = 5
    Top = 50
    Width = 48
    Height = 21
    Caption = 'Random'
    Flat = True
    OnClick = ColorButtonRandomClick
  end
  object ColorLabelB: TLabel
    Left = 56
    Top = 53
    Width = 7
    Height = 13
    Caption = 'B'
  end
  object ColorLabelG: TLabel
    Left = 56
    Top = 29
    Width = 8
    Height = 13
    Caption = 'G'
  end
  object ColorLabelR: TLabel
    Left = 56
    Top = 7
    Width = 8
    Height = 13
    Caption = 'R'
  end
  object ColorSamplePanel: TPanel
    Left = 5
    Top = 5
    Width = 48
    Height = 43
    BevelInner = bvLowered
    BevelWidth = 2
    Color = clRed
    TabOrder = 0
    OnClick = ColorSamplePanelClick
  end
  object ColorEditR: TEdit
    Left = 67
    Top = 5
    Width = 25
    Height = 18
    AutoSize = False
    BiDiMode = bdRightToLeft
    ParentBiDiMode = False
    ReadOnly = True
    TabOrder = 1
    Text = '255'
  end
  object ColorEditG: TEdit
    Left = 67
    Top = 28
    Width = 25
    Height = 18
    AutoSize = False
    BiDiMode = bdRightToLeft
    ParentBiDiMode = False
    ReadOnly = True
    TabOrder = 2
    Text = '0'
  end
  object ColorEditB: TEdit
    Left = 67
    Top = 51
    Width = 25
    Height = 18
    AutoSize = False
    BiDiMode = bdRightToLeft
    ParentBiDiMode = False
    ReadOnly = True
    TabOrder = 3
    Text = '0'
  end
  object ColorScrollR: TScrollBar
    Left = 95
    Top = 6
    Width = 111
    Height = 18
    Anchors = [akLeft, akTop, akRight]
    Max = 255
    PageSize = 0
    Position = 255
    TabOrder = 4
    OnChange = ColorScrollRChange
  end
  object ColorScrollG: TScrollBar
    Left = 95
    Top = 29
    Width = 111
    Height = 18
    Anchors = [akLeft, akTop, akRight]
    Max = 255
    PageSize = 0
    TabOrder = 5
    OnChange = ColorScrollGChange
  end
  object ColorScrollB: TScrollBar
    Left = 95
    Top = 52
    Width = 111
    Height = 18
    Anchors = [akLeft, akTop, akRight]
    Max = 255
    PageSize = 0
    TabOrder = 6
    OnChange = ColorScrollBChange
  end
  object ColorDialog: TColorDialog
    Ctl3D = True
    Options = [cdFullOpen, cdAnyColor]
    Left = 291
    Top = 194
  end
end
