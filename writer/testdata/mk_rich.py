import zipfile, struct, zlib, sys
out = sys.argv[1]
W='xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14"'
def png():
    def ch(t,d): 
        c=struct.pack('>I',len(d))+t+d
        return c+struct.pack('>I',zlib.crc32(t+d)&0xffffffff)
    raw=b''.join(b'\x00'+b'\xff\x80\x00\xff'*8 for _ in range(8))
    return b'\x89PNG\r\n\x1a\n'+ch(b'IHDR',struct.pack('>IIBBBBB',8,8,8,6,0,0,0))+ch(b'IDAT',zlib.compress(raw))+ch(b'IEND',b'')
def r(t,rpr=''):
    return f'<w:r>{"<w:rPr>"+rpr+"</w:rPr>" if rpr else ""}<w:t xml:space="preserve">{t}</w:t></w:r>'
def p(inner,ppr=''):
    return f'<w:p>{"<w:pPr>"+ppr+"</w:pPr>" if ppr else ""}{inner}</w:p>'
pic='''<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="720000" cy="720000"/><wp:docPr id="1" name="Picture 1" descr="alt"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="a.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId9"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="720000" cy="720000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>'''
box='''<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="251659264" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>3000000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="1800000" cy="720000"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="2" name="Text Box 2"/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1800000" cy="720000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>Box text one</w:t></w:r></w:p><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Box bold two</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice></mc:AlternateContent></w:r>'''
anchpic=pic.replace('wp:inline distT="0" distB="0" distL="0" distR="0"','wp:inline').replace('wp:inline','wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>100000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>100000</wp:posOffset></wp:positionV',1).replace('</wp:inline>','</wp:anchor>')
anchpic=anchpic.replace('</wp:positionV><wp:extent cx="720000" cy="720000"/>','</wp:positionV><wp:extent cx="720000" cy="720000"/><wp:wrapSquare wrapText="bothSides"/>').replace('<wp:docPr id="1" name="Picture 1" descr="alt"/>','<wp:docPr id="3" name="Picture 3"/>')
def cell(t,w=2400,extra=''):
    return f'<w:tc><w:tcPr><w:tcW w:w="{w}" w:type="dxa"/>{extra}</w:tcPr>{p(r(t))}</w:tc>'
tbl='<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="7200" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="2400"/><w:gridCol w:w="2400"/><w:gridCol w:w="2400"/></w:tblGrid>'
tbl+='<w:tr><w:trPr><w:tblHeader/></w:trPr>'+cell('H1')+cell('H2')+cell('H3')+'</w:tr>'
tbl+='<w:tr>'+cell('a1')+cell('a2 merged',4800,'<w:gridSpan w:val="2"/>')+'</w:tr>'
tbl+='<w:tr>'+cell('b1')+cell('b2')+cell('b3')+'</w:tr></w:tbl>'
fld=lambda ins,res:f'<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> {ins} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{r(res)}<w:r><w:fldChar w:fldCharType="end"/></w:r>'
body=''
body+=p(r('Title heading'),'<w:pStyle w:val="Heading1"/>')
body+=p(r('plain ')+r('bold','<w:b/>')+r(' italic','<w:i/>')+r(' red','<w:color w:val="FF0000"/>')+r(' big','<w:sz w:val="36"/>')+r(' under','<w:u w:val="single"/>')+r(' tail text.'))
body+=p(r('Bookmark: ')+'<w:bookmarkStart w:id="1" w:name="mark1"/>'+r('marked words')+'<w:bookmarkEnd w:id="1"/>'+r(' and a ')+'<w:hyperlink r:id="rId8">'+r('link text','<w:color w:val="0563C1"/><w:u w:val="single"/>')+'</w:hyperlink>'+r(' then note')+'<w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="2"/></w:r>'+r(' and ')+'<w:commentRangeStart w:id="0"/>'+r('commented')+'<w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r>'+r(' end.'))
body+=p(r('Tracked: keep ')+'<w:ins w:id="11" w:author="Ann" w:date="2026-01-01T00:00:00Z">'+r('inserted')+'</w:ins>'+'<w:del w:id="12" w:author="Ann" w:date="2026-01-01T00:00:00Z"><w:r><w:delText xml:space="preserve"> deleted</w:delText></w:r></w:del>'+r(' after.'))
body+=p(r('Control: ')+'<w:sdt><w:sdtPr><w:alias w:val="Name"/><w:tag w:val="nm"/><w:id w:val="12345"/><w:text/></w:sdtPr><w:sdtContent>'+r('Content value')+'</w:sdtContent></w:sdt>'+r(' after control.'))
body+=p(r('Page ')+fld('PAGE','1')+r(' of ')+fld('NUMPAGES','1')+r(' ref ')+fld('REF mark1 \\h','marked words'))
body+=p(r('Contents'),'<w:pStyle w:val="Heading2"/>')
body+=p(fld('TOC \\o "1-3" \\h \\z \\u','Title heading\t1'))
body+=p(r('Inline picture: ')+pic+r(' text after picture.'))
body+=p(r('Floating: ')+anchpic+r(' wraps text around the floating picture and ')+box+r(' the box, running on to fill the line well.'))
body+=tbl
body+=p(r('After table paragraph.'))
body+=p(r('Last of section one.'),'<w:sectPr><w:headerReference w:type="default" r:id="rId6"/><w:footerReference w:type="default" r:id="rId7"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>')
body+=p(r('Section two first.'))
body+=p(r('Section two second paragraph with more text.'))
body+='<w:sectPr><w:headerReference w:type="default" r:id="rId6"/><w:footerReference w:type="default" r:id="rId7"/><w:type w:val="nextPage"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>'
doc=f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {W}><w:body>{body}</w:body></w:document>'
styles=f'''<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles {W}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="MS Mincho"/><w:sz w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/></w:rPr></w:style>
<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>
<w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:basedOn w:val="TableNormal"/><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:left w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:right w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="auto"/></w:tblBorders></w:tblPr></w:style>
</w:styles>'''
foot=f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:footnotes {W}><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote><w:footnote w:id="2"><w:p><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Footnote text here.</w:t></w:r></w:p></w:footnote></w:footnotes>'
com=f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:comments {W}><w:comment w:id="0" w:author="Bob" w:date="2026-01-02T00:00:00Z" w:initials="B"><w:p><w:r><w:t>Comment body</w:t></w:r></w:p></w:comment></w:comments>'
hdr=f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:hdr {W}>{p(r("Header words"))}</w:hdr>'
ftr=f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:ftr {W}>{p(r("Footer ")+fld("PAGE","1"))}</w:ftr>'
sett=f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings {W}><w:footnotePr><w:footnote w:id="-1"/><w:footnote w:id="0"/></w:footnotePr></w:settings>'
ct='''<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/><Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/><Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/><Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/></Types>'''
rels='<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>'
R='http://schemas.openxmlformats.org/officeDocument/2006/relationships/'
drels=f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{R}styles" Target="styles.xml"/><Relationship Id="rId2" Type="{R}settings" Target="settings.xml"/><Relationship Id="rId3" Type="{R}footnotes" Target="footnotes.xml"/><Relationship Id="rId4" Type="{R}comments" Target="comments.xml"/><Relationship Id="rId6" Type="{R}header" Target="header1.xml"/><Relationship Id="rId7" Type="{R}footer" Target="footer1.xml"/><Relationship Id="rId8" Type="{R}hyperlink" Target="https://example.com/" TargetMode="External"/><Relationship Id="rId9" Type="{R}image" Target="media/image1.png"/></Relationships>'
with zipfile.ZipFile(out,'w',zipfile.ZIP_DEFLATED) as z:
    z.writestr('[Content_Types].xml',ct); z.writestr('_rels/.rels',rels)
    z.writestr('word/document.xml',doc); z.writestr('word/_rels/document.xml.rels',drels)
    z.writestr('word/styles.xml',styles); z.writestr('word/settings.xml',sett)
    z.writestr('word/footnotes.xml',foot); z.writestr('word/comments.xml',com)
    z.writestr('word/header1.xml',hdr); z.writestr('word/footer1.xml',ftr)
    z.writestr('word/media/image1.png',png())
