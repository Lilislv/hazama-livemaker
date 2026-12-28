//! LiveMaker 3 (LSB 117) command decoder. Parsing a command does not execute it.
use crate::read::{byte, bytes, count, invalid, string, take, u32_le};
use std::io;

const VERSION: u32 = 117;

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub page: String,
    pub index: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Operand {
    Variable(String),
    Integer(i32),
    Extended([u8; 10]),
    Flag(u8),
    Text(String),
}

pub type Expression = Vec<Operation>;

#[derive(Clone, Debug, PartialEq)]
pub struct Operation {
    pub operator: u8,
    pub destination: String,
    pub function: Option<u8>,
    pub operands: Vec<Operand>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Argument {
    Text(String),
    Byte(u8),
    Word(u32),
    Target(Target),
    Expression(Expression),
    ExpressionList(Vec<Expression>),
    Properties(Vec<(usize, Expression)>),
    Novel(Box<[u8]>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub name: &'static str,
    pub indent: u32,
    pub muted: bool,
    pub no_update: bool,
    pub line: u32,
    pub arguments: Vec<Argument>,
}

#[derive(Debug)]
pub struct Script {
    pub commands: Vec<Command>,
}

impl Script {
    pub fn parse(mut input: &[u8]) -> io::Result<Self> {
        let version = u32_le(&mut input)?;
        if version != VERSION {
            return Err(invalid(format!(
                "unsupported LSB version {version}; expected {VERSION}"
            )));
        }
        byte(&mut input)?;
        let rows = u32_le(&mut input)? as usize;
        let width = u32_le(&mut input)? as usize;
        let table_len = rows
            .checked_mul(width)
            .filter(|_| rows <= OPCODES.len() && (1..=64).contains(&width))
            .ok_or_else(|| invalid("invalid LSB property table dimensions"))?;
        let table: Vec<_> = take(&mut input, table_len)?.chunks_exact(width).collect();
        let length = count(&mut input, 11)?;
        let mut commands = Vec::with_capacity(length);
        for index in 0..length {
            commands.push(
                read_command(&mut input, &table)
                    .map_err(|error| invalid(format!("instruction {index}: {error}")))?,
            );
        }
        if !input.is_empty() {
            return Err(invalid(format!(
                "{} bytes after last LSB command",
                input.len()
            )));
        }
        Ok(Self { commands })
    }
}

#[derive(Clone, Copy)]
enum Field {
    PascalText,
    Byte,
    Word,
    PageTarget,
    Expr,
    ExprList,
    ExprPair,
    PropertyList,
    NovelData,
}
use Field::*;

// Field shapes for the 117 binary layout. The table index is the opcode byte.
const OPCODES: [(&str, &[Field]); 64] = [
    ("If", &[Expr]),
    ("Elseif", &[Expr]),
    ("Else", &[]),
    ("Label", &[PascalText]),
    ("Jump", &[PageTarget, Expr]),
    ("Call", &[PageTarget, PascalText, Expr, ExprList]),
    ("Exit", &[Expr]),
    ("Wait", &[Expr, Expr, Expr]),
    ("BoxNew", &[PropertyList]),
    ("ImgNew", &[PropertyList]),
    ("MesNew", &[PropertyList]),
    ("Timer", &[PropertyList]),
    ("Movie", &[PropertyList]),
    (
        "Flip",
        &[
            Expr, Expr, Expr, Expr, ExprList, Expr, ExprPair, Expr, Expr, Expr,
        ],
    ),
    ("Calc", &[Expr]),
    ("VarNew", &[PascalText, Byte, Expr, Byte]),
    ("VarDel", &[PascalText]),
    ("GetProp", &[Expr, Expr, PascalText]),
    ("SetProp", &[Expr, Expr, Expr]),
    ("ObjDel", &[Expr]),
    ("TextIns", &[NovelData, Expr, Expr, Expr, Expr]),
    ("MovieStop", &[Expr, Expr, Expr, Expr]),
    ("ClrHist", &[]),
    ("Cinema", &[PropertyList]),
    ("Caption", &[PropertyList]),
    ("Menu", &[PropertyList]),
    ("MenuClose", &[Expr]),
    ("Comment", &[PascalText]),
    ("TextClr", &[Expr]),
    ("CallHist", &[Expr, Expr, Expr, Expr, Expr]),
    ("Button", &[PropertyList]),
    ("While", &[Expr, Word]),
    ("WhileInit", &[Expr]),
    ("WhileLoop", &[Expr, Word]),
    ("Break", &[Expr, Word]),
    ("Continue", &[Expr, Word]),
    ("ParticleNew", &[PropertyList]),
    ("FireNew", &[PropertyList]),
    ("GameSave", &[Expr, PascalText, Word, Expr]),
    ("GameLoad", &[Expr]),
    ("PCReset", &[PageTarget, Byte]),
    ("Reset", &[PageTarget, Byte]),
    ("Sound", &[PropertyList]),
    ("EditNew", &[PropertyList]),
    ("MemoNew", &[PropertyList]),
    ("Terminate", &[]),
    ("DoEvent", &[]),
    ("ClrRead", &[]),
    ("MapImgNew", &[PropertyList]),
    ("WaveNew", &[PropertyList]),
    ("TileNew", &[PropertyList]),
    ("SliderNew", &[PropertyList]),
    ("ScrollbarNew", &[PropertyList]),
    ("GaugeNew", &[PropertyList]),
    ("CGCaption", &[PropertyList]),
    ("MediaPlay", &[Expr]),
    ("PrevMenuNew", &[PropertyList]),
    ("PropMotion", &[Expr, Expr, Expr, Expr, Expr, Expr, Expr]),
    ("FormatHist", &[Expr, Expr]),
    ("SaveCabinet", &[PropertyList, Expr, ExprList]),
    ("LoadCabinet", &[PropertyList, Expr, ExprList]),
    ("IFDEF", &[]),
    ("IFNDEF", &[]),
    ("ENDIF", &[]),
];

fn read_command(input: &mut &[u8], properties: &[&[u8]]) -> io::Result<Command> {
    let opcode = byte(input)? as usize;
    let &(name, fields) = OPCODES
        .get(opcode)
        .ok_or_else(|| invalid(format!("unknown LSB opcode {opcode:#04x}")))?;
    let indent = u32_le(input)?;
    let muted = byte(input)? != 0;
    let no_update = byte(input)? != 0;
    let line = u32_le(input)?;
    let arguments = fields
        .iter()
        .map(|field| read_argument(input, properties.get(opcode).copied(), *field))
        .collect::<io::Result<Vec<_>>>()
        .map_err(|error| invalid(format!("{name} on line {line}: {error}")))?;
    Ok(Command {
        name,
        indent,
        muted,
        no_update,
        line,
        arguments,
    })
}

fn read_argument(
    input: &mut &[u8],
    properties: Option<&[u8]>,
    field: Field,
) -> io::Result<Argument> {
    Ok(match field {
        PascalText => Argument::Text(string(input)?),
        Byte => Argument::Byte(byte(input)?),
        Word => Argument::Word(u32_le(input)?),
        PageTarget => Argument::Target(Target {
            page: string(input)?,
            index: u32_le(input)?,
        }),
        Expr => Argument::Expression(read_expression(input)?),
        ExprList | ExprPair => {
            let size = if matches!(field, ExprPair) {
                2
            } else {
                count(input, 4)?
            };
            let list = (0..size)
                .map(|_| read_expression(input))
                .collect::<io::Result<_>>()?;
            Argument::ExpressionList(list)
        }
        NovelData => {
            let size = u32_le(input)? as usize;
            Argument::Novel(take(input, size)?.into())
        }
        PropertyList => {
            let mut arguments = Vec::new();
            let flags = properties.ok_or_else(|| invalid("missing row in LSB property table"))?;
            for (offset, flags) in flags.iter().enumerate() {
                for bit in 0..8 {
                    if flags & (1 << bit) != 0 {
                        // LiveMaker property IDs start at one.
                        arguments.push((offset * 8 + bit + 1, read_expression(input)?));
                    }
                }
            }
            Argument::Properties(arguments)
        }
    })
}

fn read_expression(input: &mut &[u8]) -> io::Result<Expression> {
    let size = count(input, 9)?;
    let mut operations = Vec::with_capacity(size);
    for _ in 0..size {
        let operator = byte(input)?;
        let destination = string(input)?;
        let size = count(input, 2)?;
        let function = if operator == 0x0b {
            Some(byte(input)?)
        } else {
            None
        };
        let operands = (0..size)
            .map(|_| read_operand(input))
            .collect::<io::Result<_>>()?;
        operations.push(Operation {
            operator,
            destination,
            function,
            operands,
        });
    }
    Ok(operations)
}

fn read_operand(input: &mut &[u8]) -> io::Result<Operand> {
    Ok(match byte(input)? {
        0 => Operand::Variable(string(input)?),
        1 => Operand::Integer(i32::from_le_bytes(bytes(input)?)),
        2 => Operand::Extended(bytes(input)?),
        3 => Operand::Flag(byte(input)?),
        4 => Operand::Text(string(input)?),
        code => return Err(invalid(format!("unknown LSB operand {code:#04x}"))),
    })
}
