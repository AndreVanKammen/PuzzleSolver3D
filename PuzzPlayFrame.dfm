object PuzzelPlayFrame: TPuzzelPlayFrame
  Left = 0
  Top = 0
  Width = 220
  Height = 280
  TabOrder = 0
  object PlayTab: TPageControl
    Left = 0
    Top = 0
    Width = 220
    Height = 217
    ActivePage = TabDisassembling
    Align = alClient
    TabOrder = 0
    OnChange = PlayTabChange
    object TabAssembling: TTabSheet
      Caption = 'Assembling'
      object Panel3: TPanel
        Left = 0
        Top = 0
        Width = 212
        Height = 189
        Align = alClient
        BevelOuter = bvNone
        BorderWidth = 5
        TabOrder = 0
        OnEnter = Panel3Enter
        object PuzzleAnalyzeList: TListView
          Left = 5
          Top = 5
          Width = 202
          Height = 99
          Align = alClient
          Checkboxes = True
          Columns = <
            item
              Caption = 'Nr.'
              Width = 36
            end
            item
              AutoSize = True
              Caption = 'Choose position'
            end
            item
              Caption = 'Position'
              Width = 60
            end>
          Font.Charset = DEFAULT_CHARSET
          Font.Color = clWindowText
          Font.Height = -11
          Font.Name = 'MS Sans Serif'
          Font.Style = []
          ReadOnly = True
          RowSelect = True
          ParentFont = False
          TabOrder = 0
          ViewStyle = vsReport
          OnChange = PuzzleAnalyzeListChange
          OnClick = PuzzleAnalyzeListClick
          OnCustomDrawItem = PuzzleAnalyzeListCustomDrawItem
          OnSelectItem = PuzzleAnalyzeListSelectItem
        end
        object Panel4: TPanel
          Left = 5
          Top = 152
          Width = 202
          Height = 32
          Align = alBottom
          BevelOuter = bvNone
          TabOrder = 1
          object AddToAssembliesBtn: TButton
            Left = 0
            Top = 7
            Width = 94
            Height = 23
            Caption = 'Add to assemblies'
            TabOrder = 0
            OnClick = AddToAssembliesBtnClick
          end
          object GetFromAssembliesBtn: TButton
            Left = 99
            Top = 7
            Width = 103
            Height = 23
            Anchors = [akTop, akRight]
            Caption = 'Get from assemblies'
            TabOrder = 1
            OnClick = GetFromAssembliesBtnClick
          end
        end
        object GroupBox1: TGroupBox
          Left = 5
          Top = 104
          Width = 202
          Height = 48
          Align = alBottom
          Caption = 'Posible positions'
          TabOrder = 2
          object AnalyzePiecePositionTrack: TTrackBar
            Left = 2
            Top = 15
            Width = 198
            Height = 31
            Align = alClient
            Max = 100
            Min = 1
            Orientation = trHorizontal
            PageSize = 1
            Frequency = 1
            Position = 1
            SelEnd = 0
            SelStart = 0
            TabOrder = 0
            ThumbLength = 18
            TickMarks = tmBottomRight
            TickStyle = tsAuto
            OnChange = AnalyzePiecePositionTrackChange
          end
        end
      end
    end
    object TabDisassembling: TTabSheet
      Caption = 'Disassembling'
      ImageIndex = 1
      object Splitter1: TSplitter
        Left = 0
        Top = 109
        Width = 212
        Height = 6
        Cursor = crVSplit
        Align = alBottom
        ResizeStyle = rsUpdate
      end
      object Panel2: TPanel
        Left = 0
        Top = 0
        Width = 212
        Height = 109
        Align = alClient
        BevelOuter = bvNone
        Caption = 'Panel2'
        TabOrder = 0
        object MoveTree: TTreeView
          Left = 5
          Top = 38
          Width = 201
          Height = 69
          Anchors = [akLeft, akTop, akRight, akBottom]
          Indent = 19
          TabOrder = 0
          OnDblClick = Button3Click
        end
        object Button3: TButton
          Left = 5
          Top = 6
          Width = 201
          Height = 23
          Anchors = [akLeft, akTop, akRight]
          Caption = 'Analyze possible moves'
          TabOrder = 1
          OnClick = Button3Click
        end
      end
      object Panel5: TPanel
        Left = 0
        Top = 115
        Width = 212
        Height = 74
        Align = alBottom
        BevelOuter = bvNone
        Caption = 'Panel5'
        TabOrder = 1
        object Label1: TLabel
          Left = 6
          Top = -2
          Width = 109
          Height = 13
          Caption = 'Interlocking information'
        end
        object InterlockingTree: TTreeView
          Left = 5
          Top = 12
          Width = 201
          Height = 56
          Anchors = [akLeft, akTop, akRight, akBottom]
          Font.Charset = ANSI_CHARSET
          Font.Color = clWindowText
          Font.Height = -11
          Font.Name = 'Courier New'
          Font.Style = [fsBold]
          Indent = 19
          ParentFont = False
          ShowButtons = False
          ShowRoot = False
          SortType = stText
          TabOrder = 0
          OnCustomDrawItem = InterlockingTreeCustomDrawItem
        end
      end
    end
  end
  object Panel1: TPanel
    Left = 0
    Top = 217
    Width = 220
    Height = 63
    Align = alBottom
    BevelWidth = 2
    TabOrder = 1
    OnEnter = Panel1Enter
    object GroupBox3: TGroupBox
      Left = 9
      Top = 7
      Width = 202
      Height = 46
      Anchors = [akLeft, akTop, akRight]
      Caption = 'Assemblies'
      TabOrder = 0
      object SolveCurrentOpl: TTrackBar
        Left = 2
        Top = 14
        Width = 198
        Height = 27
        Hint = 'Select a sollution'
        Anchors = [akLeft, akTop, akRight]
        Max = 1
        Min = 1
        Orientation = trHorizontal
        PageSize = 1
        Frequency = 1
        Position = 1
        SelEnd = 0
        SelStart = 0
        TabOrder = 0
        ThumbLength = 18
        TickMarks = tmBottomRight
        TickStyle = tsAuto
        OnChange = SolveCurrentOplChange
      end
    end
  end
end
