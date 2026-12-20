object PuzzelSolveFrame: TPuzzelSolveFrame
  Left = 0
  Top = 0
  Width = 217
  Height = 277
  Align = alLeft
  TabOrder = 0
  object SolvePageControl: TPageControl
    Left = 0
    Top = 0
    Width = 217
    Height = 277
    ActivePage = SolveTab
    Align = alClient
    HotTrack = True
    TabOrder = 0
    OnChange = SolvePageControlChange
    object AnalyzePiecesTab: TTabSheet
      Caption = 'Analyze'
      ImageIndex = 3
      object Label5: TLabel
        Left = 4
        Top = 158
        Width = 3
        Height = 13
      end
      object Panel3: TPanel
        Left = 0
        Top = 0
        Width = 209
        Height = 249
        Align = alClient
        BevelOuter = bvNone
        BorderWidth = 5
        TabOrder = 0
        object GroupBox1: TGroupBox
          Left = 5
          Top = 196
          Width = 199
          Height = 48
          Align = alBottom
          Caption = 'Posible positions'
          TabOrder = 0
          object AnlyzePiecePositionTrack: TTrackBar
            Left = 2
            Top = 15
            Width = 195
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
            OnChange = AnlyzePiecePositionTrackChange
          end
        end
        object PuzzleAnalyzeList: TListView
          Left = 5
          Top = 37
          Width = 199
          Height = 159
          Align = alClient
          Columns = <
            item
              Caption = 'Nr.'
              Width = 36
            end
            item
              AutoSize = True
              Caption = 'Blocks'
            end
            item
              AutoSize = True
              Caption = 'Positions'
            end>
          ReadOnly = True
          RowSelect = True
          TabOrder = 1
          ViewStyle = vsReport
          OnSelectItem = PuzzleAnalyzeListSelectItem
        end
        object Panel4: TPanel
          Left = 5
          Top = 5
          Width = 199
          Height = 32
          Align = alTop
          BevelOuter = bvNone
          Caption = 'Panel4'
          TabOrder = 2
          object AnalyzeButton: TButton
            Left = 0
            Top = 2
            Width = 196
            Height = 23
            Anchors = [akLeft, akTop, akRight]
            Caption = 'Analyze pieces'
            TabOrder = 0
            OnClick = ButtStartZoekenClick
          end
        end
      end
    end
    object SolveTab: TTabSheet
      Caption = 'Solving'
      object Panel2: TPanel
        Left = 0
        Top = 0
        Width = 209
        Height = 249
        Align = alClient
        BevelOuter = bvNone
        BorderWidth = 5
        TabOrder = 0
        object ButtStartZoeken: TSpeedButton
          Left = 5
          Top = 117
          Width = 96
          Height = 22
          Hint = 'Click here to start searching for a sollution'
          Caption = 'Start solving'
          OnClick = ButtStartZoekenClick
        end
        object SolveInfoPanel: TPanel
          Left = 5
          Top = 182
          Width = 199
          Height = 17
          Anchors = [akLeft, akTop, akRight]
          BevelOuter = bvLowered
          TabOrder = 3
        end
        object ClearSolutionsButton: TButton
          Left = 107
          Top = 117
          Width = 96
          Height = 22
          Anchors = [akTop, akRight]
          Caption = 'Clear solutions'
          TabOrder = 0
          OnClick = ClearSolutionsButtonClick
        end
        object PageControl1: TPageControl
          Left = 5
          Top = 129
          Width = 199
          Height = 115
          ActivePage = TabSheet1
          Align = alBottom
          TabOrder = 1
          object TabSheet1: TTabSheet
            Caption = 'Progress'
            object ProgressLabel: TLabel
              Left = 3
              Top = 5
              Width = 47
              Height = 13
              Caption = '100.000%'
            end
            object Label4: TLabel
              Left = 3
              Top = 23
              Width = 88
              Height = 13
              Caption = 'Estimated time left:'
            end
            object EstTimeLeft: TLabel
              Left = 96
              Top = 23
              Width = 91
              Height = 13
              Alignment = taRightJustify
              Anchors = [akLeft, akTop, akRight]
              AutoSize = False
              Caption = '                       0'
            end
            object Label7: TLabel
              Left = 3
              Top = 55
              Width = 55
              Height = 13
              Caption = 'Assemblies:'
            end
            object Label3: TLabel
              Left = 3
              Top = 71
              Width = 46
              Height = 13
              Caption = 'Solutions:'
            end
            object SolutionsLabel: TLabel
              Left = 56
              Top = 71
              Width = 131
              Height = 13
              Alignment = taRightJustify
              Anchors = [akLeft, akTop, akRight]
              AutoSize = False
              Caption = '                                  0'
            end
            object AssembliesLabel: TLabel
              Left = 64
              Top = 55
              Width = 123
              Height = 13
              Alignment = taRightJustify
              Anchors = [akLeft, akTop, akRight]
              AutoSize = False
              Caption = '                       0'
            end
            object Label10: TLabel
              Left = 3
              Top = 39
              Width = 63
              Height = 13
              Caption = 'Elapsed time:'
            end
            object ElapsedTimeLabel: TLabel
              Left = 96
              Top = 39
              Width = 91
              Height = 13
              Alignment = taRightJustify
              Anchors = [akLeft, akTop, akRight]
              AutoSize = False
              Caption = '                       0'
            end
            object SolveProgress: TProgressBar
              Left = 56
              Top = 5
              Width = 132
              Height = 13
              Anchors = [akLeft, akTop, akRight]
              Min = 0
              Max = 10000
              Smooth = True
              TabOrder = 0
            end
          end
          object TabSheet2: TTabSheet
            Caption = 'Tracking'
            ImageIndex = 1
            object Label8: TLabel
              Left = 169
              Top = 46
              Width = 20
              Height = 13
              Anchors = [akTop, akRight]
              Caption = 'Fast'
            end
            object Label9: TLabel
              Left = 3
              Top = 46
              Width = 23
              Height = 13
              Caption = 'Slow'
            end
            object Label6: TLabel
              Left = 3
              Top = 68
              Width = 69
              Height = 13
              Caption = 'Current action:'
            end
            object StatusLabel: TLabel
              Left = 79
              Top = 68
              Width = 110
              Height = 13
              Alignment = taRightJustify
              Anchors = [akLeft, akTop, akRight]
              AutoSize = False
              Caption = 'disassembling'
            end
            object TrackAssemblingCheck: TCheckBox
              Left = 4
              Top = 5
              Width = 91
              Height = 16
              Caption = 'Assembling'
              TabOrder = 0
              OnClick = TrackAssemblingCheckClick
            end
            object SolveSpeed: TTrackBar
              Left = -1
              Top = 26
              Width = 196
              Height = 18
              Hint = 'Solve speed'
              Anchors = [akLeft, akTop, akRight]
              Max = 500
              Orientation = trHorizontal
              Frequency = 50
              Position = 500
              SelEnd = 0
              SelStart = 0
              TabOrder = 1
              ThumbLength = 11
              TickMarks = tmBottomRight
              TickStyle = tsAuto
              OnChange = SolveSpeedChange
            end
            object TrackDisassemblingCheck: TCheckBox
              Left = 99
              Top = 5
              Width = 91
              Height = 17
              Anchors = [akTop, akRight]
              Caption = 'Disassembling'
              TabOrder = 2
              OnClick = TrackDisassemblingCheckClick
            end
            object NextButton: TButton
              Left = 161
              Top = 26
              Width = 29
              Height = 18
              Anchors = [akTop, akRight]
              Caption = 'Next'
              Enabled = False
              TabOrder = 3
              Visible = False
              OnClick = NextButtonClick
            end
          end
          object TabSheet3: TTabSheet
            Caption = 'Statistics'
            ImageIndex = 2
            object ChecksLabel: TLabel
              Left = 85
              Top = 5
              Width = 100
              Height = 13
              Alignment = taRightJustify
              Anchors = [akLeft, akTop, akRight]
              AutoSize = False
              Caption = '0'
            end
            object BacktrackLabel: TLabel
              Left = 45
              Top = 37
              Width = 140
              Height = 13
              Alignment = taRightJustify
              Anchors = [akLeft, akTop, akRight]
              AutoSize = False
              Caption = '0 backtracks/solution'
            end
            object PlacementsAssLabel: TLabel
              Left = 44
              Top = 53
              Width = 141
              Height = 13
              Alignment = taRightJustify
              Anchors = [akLeft, akTop, akRight]
              AutoSize = False
              Caption = '0 placements/solution'
            end
            object PlacementLabel: TLabel
              Left = 85
              Top = 21
              Width = 100
              Height = 13
              Alignment = taRightJustify
              Anchors = [akLeft, akTop, akRight]
              AutoSize = False
              Caption = '0'
            end
            object Label11: TLabel
              Left = 3
              Top = 37
              Width = 40
              Height = 13
              Caption = 'Dificulty:'
            end
            object Label12: TLabel
              Left = 3
              Top = 5
              Width = 80
              Height = 13
              Caption = 'Pieces checked:'
            end
            object Label13: TLabel
              Left = 3
              Top = 21
              Width = 65
              Height = 13
              Caption = 'Piece placed:'
            end
          end
        end
        object GroupBox2: TGroupBox
          Left = 5
          Top = 5
          Width = 199
          Height = 90
          Align = alTop
          Caption = 'Solve options'
          TabOrder = 2
          object SaveSolutionsCheck: TCheckBox
            Left = 7
            Top = 52
            Width = 183
            Height = 17
            Caption = 'Save solutions'
            Checked = True
            State = cbChecked
            TabOrder = 3
            OnClick = SaveSolutionsCheckClick
          end
          object DisassembleCheck: TCheckBox
            Left = 7
            Top = 34
            Width = 183
            Height = 17
            Caption = 'Solve disassembly'
            Checked = True
            State = cbChecked
            TabOrder = 0
            OnClick = DisassembleCheckClick
          end
          object OuterLimitsCheck: TCheckBox
            Left = 7
            Top = 16
            Width = 190
            Height = 17
            Caption = 'Outer limits of result must be filled'
            Checked = True
            State = cbChecked
            TabOrder = 1
            OnClick = OuterLimitsCheckClick
          end
          object AllowDoubleSolutionsCheck: TCheckBox
            Left = 7
            Top = 70
            Width = 187
            Height = 17
            Caption = 'Allow symetric/mirrored solutions'
            TabOrder = 2
            OnClick = AllowDoubleSolutionsCheckClick
          end
          object ScanForPlacementCheck: TCheckBox
            Left = 7
            Top = 90
            Width = 187
            Height = 13
            Caption = 'Use fixed positions for solving'
            TabOrder = 4
            Visible = False
            OnClick = ScanForPlacementCheckClick
          end
        end
        object GroupBox3: TGroupBox
          Left = 5
          Top = 142
          Width = 199
          Height = 35
          Anchors = [akLeft, akTop, akRight]
          Caption = 'Priority'
          TabOrder = 4
          object Label14: TLabel
            Left = 172
            Top = 17
            Width = 22
            Height = 13
            Anchors = [akTop, akRight]
            Caption = 'High'
          end
          object Label15: TLabel
            Left = 8
            Top = 17
            Width = 20
            Height = 13
            Caption = 'Low'
          end
          object PriorityTrack: TTrackBar
            Left = 31
            Top = 13
            Width = 139
            Height = 16
            Anchors = [akLeft, akTop, akRight]
            Max = 6
            Orientation = trHorizontal
            PageSize = 1
            Frequency = 1
            Position = 3
            SelEnd = 0
            SelStart = 0
            TabOrder = 0
            ThumbLength = 11
            TickMarks = tmBottomRight
            TickStyle = tsAuto
            OnChange = PriorityTrackChange
          end
        end
      end
    end
    object SolutionTab: TTabSheet
      Caption = 'Solutions'
      ImageIndex = 2
      object Panel1: TPanel
        Left = 0
        Top = 0
        Width = 209
        Height = 126
        Align = alTop
        BevelOuter = bvNone
        TabOrder = 0
        object AutoInEnUit: TSpeedButton
          Left = 7
          Top = 84
          Width = 22
          Height = 21
          Hint = 'Animate the assembly/disassembly of the puzzle'
          AllowAllUp = True
          GroupIndex = 2
          Flat = True
          Glyph.Data = {
            26050000424D260500000000000036040000280000000F0000000F0000000100
            080000000000F0000000120B0000120B00000001000000000000000000000000
            8000008000000080800080000000800080008080000080808000C0DCC000F0CA
            A600AA3F2A00FF3F2A00005F2A00555F2A00AA5F2A00FF5F2A00007F2A00557F
            2A00AA7F2A00FF7F2A00009F2A00559F2A00AA9F2A00FF9F2A0000BF2A0055BF
            2A00AABF2A00FFBF2A0000DF2A0055DF2A00AADF2A00FFDF2A0000FF2A0055FF
            2A00AAFF2A00FFFF2A000000550055005500AA005500FF005500001F5500551F
            5500AA1F5500FF1F5500003F5500553F5500AA3F5500FF3F5500005F5500555F
            5500AA5F5500FF5F5500007F5500557F5500AA7F5500FF7F5500009F5500559F
            5500AA9F5500FF9F550000BF550055BF5500AABF5500FFBF550000DF550055DF
            5500AADF5500FFDF550000FF550055FF5500AAFF5500FFFF550000007F005500
            7F00AA007F00FF007F00001F7F00551F7F00AA1F7F00FF1F7F00003F7F00553F
            7F00AA3F7F00FF3F7F00005F7F00555F7F00AA5F7F00FF5F7F00007F7F00557F
            7F00AA7F7F00FF7F7F00009F7F00559F7F00AA9F7F00FF9F7F0000BF7F0055BF
            7F00AABF7F00FFBF7F0000DF7F0055DF7F00AADF7F00FFDF7F0000FF7F0055FF
            7F00AAFF7F00FFFF7F000000AA005500AA00AA00AA00FF00AA00001FAA00551F
            AA00AA1FAA00FF1FAA00003FAA00553FAA00AA3FAA00FF3FAA00005FAA00555F
            AA00AA5FAA00FF5FAA00007FAA00557FAA00AA7FAA00FF7FAA00009FAA00559F
            AA00AA9FAA00FF9FAA0000BFAA0055BFAA00AABFAA00FFBFAA0000DFAA0055DF
            AA00AADFAA00FFDFAA0000FFAA0055FFAA00AAFFAA00FFFFAA000000D4005500
            D400AA00D400FF00D400001FD400551FD400AA1FD400FF1FD400003FD400553F
            D400AA3FD400FF3FD400005FD400555FD400AA5FD400FF5FD400007FD400557F
            D400AA7FD400FF7FD400009FD400559FD400AA9FD400FF9FD40000BFD40055BF
            D400AABFD400FFBFD40000DFD40055DFD400AADFD400FFDFD40000FFD40055FF
            D400AAFFD400FFFFD4005500FF00AA00FF00001FFF00551FFF00AA1FFF00FF1F
            FF00003FFF00553FFF00AA3FFF00FF3FFF00005FFF00555FFF00AA5FFF00FF5F
            FF00007FFF00557FFF00AA7FFF00FF7FFF00009FFF00559FFF00AA9FFF00FF9F
            FF0000BFFF0055BFFF00AABFFF00FFBFFF0000DFFF0055DFFF00AADFFF00FFDF
            FF0055FFFF00AAFFFF00FFCCCC00FFCCFF00FFFF3300FFFF6600FFFF9900FFFF
            CC00007F0000557F0000AA7F0000FF7F0000009F0000559F0000AA9F0000FF9F
            000000BF000055BF0000AABF0000FFBF000000DF000055DF0000AADF0000FFDF
            000055FF0000AAFF000000002A0055002A00AA002A00FF002A00001F2A00551F
            2A00AA1F2A00FF1F2A00003F2A00553F2A00F0FBFF00A4A0A000808080000000
            FF0000FF000000FFFF00FF000000FF00FF00FFFF0000FFFFFF000808080808FC
            FCFCFCFC080808080800080808FCFCDFDFF9DFDFFCFC080808000808FCDFF9DF
            DFF9DFDFF9DFFC08080008FCDFDFDFF9DFDFDFF9DFDFDFFC080008FCF9DFDFDF
            DFDFDFDFDFDFF9FC0800FCDFDFF9DFDFDFDFDFF9DFF9DFDFFC00FCDFDFDFDFDF
            DFDFF9F9DFDFDFDFFC00FCF9F9DFDFDFDFF9F9DFDFDFF9F9FC00FCDFDFDFDFDF
            DFF9DFDFDFDFDFDFFC00FCDFDFF9DFDFDFF9DFDFDFF9DFDFFC0008FCF9DFDFDF
            DFF9DFDFDFDFF9FC080008FCDFDFDFF9DFF9DFF9DFDFDFFC08000808FCDFF9DF
            DFF9DFDFF9DFFC080800080808FCFCDFDFF9DFDFFCFC080808000808080808FC
            FCFCFCFC080808080800}
          Layout = blGlyphRight
        end
        object Label1: TLabel
          Left = 7
          Top = 68
          Width = 101
          Height = 13
          Caption = 'Disassembly progress'
        end
        object Label2: TLabel
          Left = 7
          Top = 5
          Width = 69
          Height = 13
          Caption = 'Select solution'
        end
        object SolveOplCountValue: TLabel
          Left = 155
          Top = 5
          Width = 45
          Height = 13
          Alignment = taRightJustify
          Anchors = [akTop]
          Caption = '               '
        end
        object ExplodeButton: TSpeedButton
          Left = 7
          Top = 46
          Width = 191
          Height = 19
          AllowAllUp = True
          Anchors = [akLeft, akTop, akRight]
          GroupIndex = 5
          Caption = 'Explode'
          OnClick = ExplodeButtonClick
        end
        object SolutionInfoLabel: TLabel
          Left = 66
          Top = 110
          Width = 132
          Height = 13
          Anchors = [akLeft, akTop, akRight]
          AutoSize = False
        end
        object Label16: TLabel
          Left = 7
          Top = 110
          Width = 54
          Height = 13
          Caption = 'Shift levels:'
        end
        object SolveOplPos: TTrackBar
          Left = 29
          Top = 81
          Width = 176
          Height = 27
          Hint = 'Sets the progress of assembly/disambly'
          Anchors = [akLeft, akTop, akRight]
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
          OnChange = SolveOplPosChange
        end
        object SolveCurrentOpl: TTrackBar
          Left = 1
          Top = 17
          Width = 204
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
          TabOrder = 1
          ThumbLength = 18
          TickMarks = tmBottomRight
          TickStyle = tsAuto
          OnChange = SolveCurrentOplChange
        end
      end
      object ShowPiecePanel: TPanel
        Left = 0
        Top = 126
        Width = 209
        Height = 74
        Align = alClient
        BevelOuter = bvNone
        Color = clBlack
        TabOrder = 1
      end
      object SolveOplPiece: TCheckListBox
        Left = 0
        Top = 200
        Width = 209
        Height = 49
        Hint = 'Click the checkboxes to make pieces transparant'
        OnClickCheck = SolveOplPieceClickCheck
        Align = alBottom
        Color = clBlack
        Columns = 7
        Font.Charset = DEFAULT_CHARSET
        Font.Color = clYellow
        Font.Height = -11
        Font.Name = 'MS Sans Serif'
        Font.Style = []
        ItemHeight = 13
        Items.Strings = (
          'Piece 1'
          'Piece 2'
          'Piece 3'
          'Piece 4')
        ParentFont = False
        Style = lbOwnerDrawFixed
        TabOrder = 2
        OnClick = SolveOplPieceClick
        OnDrawItem = SolveOplPieceDrawItem
      end
    end
  end
  object InEnUitElkaarTimer: TTimer
    Interval = 100
    OnTimer = InEnUitElkaarTimerTimer
    Left = 157
    Top = 346
  end
  object UpdateVCLTimer: TTimer
    OnTimer = UpdateVCLTimerTimer
    Left = 114
    Top = 256
  end
end
